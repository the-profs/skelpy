# Mistakes

Each mistake the compiler names has a page here: what it means, why the language refuses it, and the program mended. `skelpy explain <name>` prints a page, `skelpy check --json` and `skelpy mcp` give the name of each mistake with it, and `get_documentation` gives the page as `errors/<name>`.

Some mistakes have a fix the compiler is sure of: a name one slip away from only one declared name, and an import that nothing uses. `skelpy check --fix` makes those edits and checks again, and `check --json` and `skelpy mcp` give them as edits. A mistake that is a rule working, as an `allow` missing or a field a view does not show, has no sure fix: mending it decides who may do or see something, which is the person's to decide, and the page says how.

Each page shows a program with the mistake and the same program mended; both are checked by the tests of this repository.

## unknown-name

A name that the program does not declare: a value, an effect, a pure, a record, a type, a screen, a tag, a view, a flow, or an input. Most often it is a slip of the keys, and when one declared name is nearest, and no other as near, the compiler gives the edit. A word that is near a name and is no slip of it is asked, and never changed. `_` stands where a name is not wanted, `|_, count| count`, and is no name to read.

```sky wrong
shared stock = 5

effect buy() {
  allow anyone
  stok <- stock - 1
}
```

```sky
shared stock = 5

effect buy() {
  allow anyone
  stock <- stock - 1
}
```

A name of another module is reached through it, `orders.place`, and must be exported there: see `private`. What `locks` names is a `shared`, and so is what a flow or a relation is of. A component reads what it is given and what the whole program declares, and no name of the screen it is put in: what it reads of one is given to it, in the `props` of its setup.

A kind has the methods of [the library](reference.md#forms) and no others: the mistake lists them, or writes what is said here for a name of another language, and says the kind that has the one asked for: a `Time` has no `hour()`, since an hour is of a zone, `now.in_zone("Europe/Rome").hour()`. A kind is asked only what it has, `Date.of(...)` and `Date.parse(...)`, and its name alone is not a value. `now` is the time of the call of an effect: a pure takes the time as a parameter, `at: Time`, and a page reads one that the program keeps. The units of a length of time are `ms`, `s`, `min`, `hour`, `hours`, `day`, `days`, `year`, and `years`.

## no-field

A field that the record does not have, read or written. A slip of the keys gets the edit, as for a name. A query reads its rows as the record it names, so the columns its select names are the fields of that record: a column the record does not have is refused, and so is a field no column gives, unless it is an `Option`. What a tuple holds is read by its place, from 0: of an `(Int, Text)`, `pair.0` and `pair.1`.

```sky wrong
record Item {
  id: Id
  label: Text
}

shared items: List[Item] = []

effect add(text: Text) {
  allow anyone
  items[caller] <- Item { id: caller, lable: text }
}
```

```sky
record Item {
  id: Id
  label: Text
}

shared items: List[Item] = []

effect add(text: Text) {
  allow anyone
  items[caller] <- Item { id: caller, label: text }
}
```

## wrong-kind

A value of one kind where another is asked for: a `Text` into an `Int`, an `Int` into a `Float`, an amount of one currency into another, a list where a set is declared, a condition that is not a `Bool`, an effect that says what it gives, `-> Int`, and has a way through it that gives nothing, or that gives something and does not say it, an input of a page whose `type` gives a time where a `Date` is held. The message says what was asked and what was found. Mend the value, not the declaration, unless the declaration is what is wrong.

A value that is no `Bool` does not stand for one. `if note`, `if stock`, or `allow orders[id].owner` compiles in some languages, and each takes another value for no; the condition says what it asks: `note != ""`, `stock > 0`, `lines.length() > 0`, `found is some`, `caller == operator`.

```sky wrong
shared stock = 5

effect restock(n: Text) {
  allow caller == operator
  stock <- n
}
```

```sky
shared stock = 5

effect restock(n: Int) {
  allow caller == operator
  stock <- n
}
```

## number

A number that does not fit its place: one its kind does not hold, two of two kinds, or one that would be rounded without a word of how. Each kind of number is its own ([the reference](reference.md#numbers)), and a value never becomes another kind by itself, so what a program loses, and where, is written in it.

- **`256 is larger than a u8 holds, 255`.** A number written takes the kind of its place, and that kind does not hold it. Write a number it holds, or declare a larger kind.
- **`cannot * Decimal and Int`.** Both sides of an operator are of one kind. `Decimal.of(n)` gives an `Int` as a `Decimal`, and `Int.of(x)` stops the effect when `x` has digits after its point. A number written, `rate * 2`, needs neither. The count of a shift is an `Int`, whatever it shifts.
- **`a division of Decimals is not exact, and says how it rounds`.** Ten over three has no last digit: `a.divide(b, 4, "half_even")` says how many digits are kept after the point and how the last is rounded. So does a mean, `rows.sum(|r| r.rate).divide(Decimal.of(rows.length()), 4, "half_even")`.
- **`a division of two amounts is not exact, and says how it rounds`.** How many times one amount goes in another is a number, `paid.divide(total, 4, "half_even")`, and an amount over a number is an amount, `gross.divide(1.22, "half_even")`, or parts that add back to it, `total.split(3)`.
- **`an amount times a Decimal says how it rounds`.** An amount is a whole number of cents: `price.times(rate, "half_even")`, or `price.percent(22, "half_even")`. An amount is written so too, `1050 eur` and not `10.50 eur`, and it never meets a `Float`.
- **`& is of the bits of whole numbers, and this is Decimal`.** `&`, `|`, `^`, `~`, `<<`, and `>>` work on an `Int` or a kind of a fixed size, and a kind without a sign takes no minus.
- **`i64 is Int`.** One kind has one name, and `f64` is `Float`. `check --fix` writes it.

```sky wrong
shared rate = 0.22

pure tax(price: Money[eur]) -> Money[eur] { price * rate }
pure hourly(day: Decimal, hours: Int) -> Decimal { day / hours }
pure mask() -> u8 { 256 }
```

```sky
shared rate = 0.22

pure tax(price: Money[eur]) -> Money[eur] { price.times(rate, "half_even") }
pure hourly(day: Decimal, hours: Int) -> Decimal { day.divide(Decimal.of(hours), 2, "half_even") }
pure mask() -> u8 { 255 }
```

A number that is no mistake here may still not be held when the program runs, `u8.of(n)` of 300: the effect stops, and nothing is written. `u8.holds(n)` asks first, and `u8.parse(text)` gives an `Option` of what a person typed. A value of another kind given where one is asked for, an `Int` to a parameter that is a `Float`, is a [wrong-kind](#wrong-kind).

## time

A time, a length of time, or a day where another of them is asked for, or a whole number in the place of one. A `Time` is an instant, a `Duration` what lies between two, a `Date` a day of the calendar, a `TimeOfDay` an hour of any day, and a `Zoned` an instant read in a zone. Each is a kind of its own ([the reference](reference.md#time-and-the-calendar)), so `600000` never says whether it is milliseconds, and a day never stands for an instant that is another day elsewhere.

- **`cannot + Time and Int`.** A `Time` moves by a `Duration`, which has a unit: `now + 10.min`. An `Int` that counts units is multiplied by one, `now + minutes * 1.min`.
- **`cannot order Duration and Int`.** Two times are a `Duration` apart: `now - made > 10.min`.
- **`minutes returns Int, found Duration`.** A `Duration` divided by another is an `Int`, how many whole times it holds it: `(now - made) / 1.min`. The milliseconds of a `Time` are `(made - Time.epoch) / 1.ms`, and `Time.epoch + n * 1.ms` is the `Time` of a number of them.
- **`cannot + Date and Duration`.** A `Date` moves by a count of days, `due + 30`, and by `due.plus_months(1)`: a day of the calendar is not always 24 hours.
- **`cannot compare Date with Time`.** The day of an instant is of a zone, `now.in_zone("Europe/Rome").date()`, and the instant of a day is of one too, `due.start("Europe/Rome").time()`.
- **`cannot order Zoned and Time`.** The instant of a `Zoned` is its `time()`.
- **`cannot + TimeOfDay and Duration`.** An hour later is of a day and a zone, where the clocks may change: `day.at(opens, "Europe/Rome") + 90.min`, whose `time_of_day()` is the hour then. Two `TimeOfDay`s are a `Duration` apart, `closes - opens`.
- **`cannot order TimeOfDay and Time`.** The hour of an instant is of a zone, `now.in_zone("Europe/Rome").time_of_day()`.
- **`after waits a Duration, or until a Time or a Zoned, found Date`.** A message is due at an instant, `after (day.at("09:00", "Europe/Rome")) open(id)`. A time that is worked out is written in parentheses, `after (wait) open(id)`, and one that is not without them, `after 5.min open(id)`.

```sky wrong
record Loan {
  id: Id
  made: Time
  due: Date
}

shared loans: List[Loan] = []

pure minutes(from: Time, to: Time) -> Int { to - from }

effect lend(days: Int) {
  allow anyone
  let id = Id.new()
  loans[id] <- Loan { id: id, made: now, due: now + days }
}

effect give_back(id: Id) {
  allow anyone
  if loans[id] is some(loan) and now - loan.made < 600000 {
    reject "keep it for ten minutes"
  }
  drop loans[id]
}
```

```sky
record Loan {
  id: Id
  made: Time
  due: Date
}

shared loans: List[Loan] = []

pure minutes(from: Time, to: Time) -> Int { (to - from) / 1.min }

effect lend(days: Int) {
  allow anyone
  let id = Id.new()
  loans[id] <- Loan { id: id, made: now, due: now.in_zone("Europe/Rome").date() + days }
}

effect give_back(id: Id) {
  allow anyone
  if loans[id] is some(loan) and now - loan.made < 10.min {
    reject "keep it for ten minutes"
  }
  drop loans[id]
}
```

## calendar

A day, a time zone, a time of day, or a length of time that is none, written in the program. What is written is read when the program compiles, so it never stops an effect later.

- **`2026-02-30 is not a day of the calendar`.** `Date.of(2026, 2, 28)` takes a day the calendar has, from the year 1 to the year 9999. The last day of a month is the day before the first of the next, `Date.of(2026, 3, 1) - 1`, and the days from one to another are `(0..to - from).map(|n| from + n)`.
- **`Date.of writes a day in numbers, and one of these is worked out`.** `Date.of_parts(year, 1, 1)` makes a day of numbers that are worked out, an `Option`, since they may be no day.
- **`Europe/Roma is not a time zone`.** A zone is a name of the time-zone database, `Europe/Rome`, `America/New_York`, or `UTC`, or an offset, `+01:00`.
- **`9:30 is not a time of day`.** A time of day has two digits for each part, `"09:30"` or `"09:30:15"`, from `"00:00"` to `"23:59:59"`.
- **`9999999999999999.days is longer than a Duration holds`.** A `Duration` is 64 bits of milliseconds, about 292 million years.

```sky wrong
pure closing() -> Date { Date.of(2026, 2, 30) }
pure opens(day: Date) -> Zoned { day.at("9:30", "Europe/Roma") }
pure first(year: Int) -> Date { Date.of(year, 1, 1) }
```

```sky
pure closing() -> Date { Date.of(2026, 3, 1) - 1 }
pure opens(day: Date) -> Zoned { day.at("09:30", "Europe/Rome") }
pure first(year: Int) -> Option[Date] { Date.of_parts(year, 1, 1) }
```

One that is worked out is known only when the program runs, and is an `Option`: `Date.of_parts(y, m, d)`, `TimeOfDay.of_parts(hour, minute)`, and, of a text, `Date.parse(text)`, `TimeOfDay.parse(text)`, `Zone.parse(text)`, `Time.parse(text)`, and `Duration.parse(text)`. A `Text` given where a `Zone` or a `TimeOfDay` is asked for is a [wrong-kind](#wrong-kind).

## json

A text of JSON read, or a value written as JSON, in a way that says too little. `Json.read[Tile](text)` names the kind that the text is read as, and gives a `Result`: the value, or what is wrong with the text and where. `Json.write(value)` gives the text.

- **`Json.read says the kind that it reads a text as`.** The kind stands between brackets, `Json.read[List[Tile]](text)`. JSON whose form is not known before is read as `Json`, an enum of what JSON holds, which a `match` takes apart.
- **`Json has read and write, and not parse`.** Other languages call them `parse` and `stringify`, or `loads` and `dumps`.
- **`JSON is read as a kind that is known where it is written, and T is another in each call`.** A pure that takes kinds is given what reads the text, `read: pure(Text) -> Result[T, Text]`.
- **`JSON is read as a value, a record, an enum, or a list, and secret is not one`.** A key comes from the environment, and is read from no text.

```sky wrong
record Tile { colour: Text, side: Int }
pure tiles(text: Text) -> List[Tile] { Json.read(text) }
pure line(tile: Tile) -> Text { Json.stringify(tile) }
```

```sky
record Tile { colour: Text, side: Int }
pure tiles(text: Text) -> Result[List[Tile], Text] { Json.read[List[Tile]](text) }
pure line(tile: Tile) -> Text { Json.write(tile) }
```

What each kind is in JSON is in the [reference](reference.md#json).

## signature

A signature checked in a way that says too little, or where a check proves nothing. `key.verify(message, signature, "ed25519")` says whether the signature is one of the message by the key.

- **`verify says how the message is signed, as one of "ed25519", ...`.** The program writes how, a word of the list, and does not read it from the message: a token whose own head names the way it is checked is checked as its forger likes. A program that takes two ways has a line for each, chosen by the key.
- **`verify is only available inside an effect`**, and **`sealed checks a signature with verify, which is only available inside an effect`**, of a pure that a window, a flow, an invariant, or the start of a `shared` calls. A window is in the hands of who is checked, so what it says of a signature proves nothing. An effect checks it, in its `allow` most often, and writes what it found.
- **`a signature of ed25519 is checked with the public key, which is Bytes and no secret`.** A secret checks a code that was made with it, `"hmac_sha256"` or `"hmac_sha512"`. A public key is no secret, and the program may write it.

```sky wrong
shared scores: List[Int] = []

pure made(key: Bytes, line: Text, seal: Bytes, how: Text) -> Bool { key.verify(line.bytes(), seal, how) }
```

```sky
shared scores: List[Int] = []

pure made(key: Bytes, line: Text, seal: Bytes) -> Bool { key.verify(line.bytes(), seal, "ed25519") }

effect keep(key: Bytes, score: Int, seal: Bytes) locks scores {
  allow made(key, "score {score}", seal)
  scores <- scores + [score]
}
```

Each way, with the signature and the key it takes, is in the [reference](reference.md#hashes-and-signatures).

## endless

A record that holds one of itself, by a field or through another record, can never be made: the first would need a second, and the second a third. So can no value of an enum whose every tag holds one of it. A `List`, a `Map`, a `Set`, and an `Option` may be empty, which ends it, and so does a tag that holds none.

```sky wrong
record Folder {
  id: Id
  name: Text
  inside: Folder
}

enum Tree { Node(Tree, Int, Tree) }
```

```sky
record Folder {
  id: Id
  name: Text
  inside: Option[Id]
}

enum Tree { Leaf, Node(Tree, Int, Tree) }
```

## map-key

A key of a map, or what a set holds, that cannot be one, or that is not of the kind of the others. A key is found by being equal to another whole, so it is a number, a `Text`, a `Bool`, an `Id`, a `Time`, a `Duration`, a `Date`, an amount, `Bytes`, or a tuple or a tag of these.

- **`List[Text] is not a key`.** A record, a list, an `Option`, a map, a set, and a `Zoned` are not keys, and neither is a tag of an enum that holds one of them. A row is known by its `id`, and a key of two parts is a tuple, `Map[(Id, Date), Int]`.
- **`"tea" is a key twice`.** A map has one value for a key, so one of the two written would be lost. `Map.of(pairs)` takes a list whose keys may repeat, and keeps the last.
- **`the keys of this map are Text, and this is Int`.** A map is read by a key of its kind.

```sky wrong
record Room {
  id: Id
  name: Text
}

shared booked: Map[Room, Date] = [:]
shared prices = ["tea": 250, "cocoa": 400, "tea": 300]
```

```sky
record Room {
  id: Id
  name: Text
}

shared booked: Map[(Id, Date), Int] = [:]
shared prices = ["tea": 300, "cocoa": 400]
```

## name-taken

A name says one thing wherever it can be seen. A parameter, a row of a `for`, or a name of a flow, that is spelled as something seen from there would hide it, and a rule read from names, who may call an effect or which rows a flow keeps, would say something else than it looks to. In a flow, a parameter named as a field of its rows would make `where status == status` true of every row. A `let` may take the place of a local before it, `let total = total + 1`, and of nothing else. What a function is given has a name of its own too: with `shelf` a name of the lines around it, `shelves.sum(|one| one.used)`.

A tag is a name of its enum, `Token.If`, and of the file by itself, `If`, when nothing else there has the name. Where another enum has a tag `If`, or a record is named so, it is written with its enum.

```sky wrong
record Job {
  id: Id
  status: Text
}

shared jobs: List[Job] = []

view JobRow(Job) {
  allow anyone
  id
  status
}

flow by_status(jobs, status: Text) as JobRow where status == status
```

```sky
record Job {
  id: Id
  status: Text
}

shared jobs: List[Job] = []

view JobRow(Job) {
  allow anyone
  id
  status
}

flow by_status(jobs, wanted: Text) as JobRow where status == wanted
```

## kind-unknown

A value whose kind nothing says. Every kind is known before the program runs: a shared value takes its kind from its start and from what its effects and tests write into it, `shared totals = []` from `totals <- [5 eur]`, and `orders = []` from `orders[id] <- Order { ... }`. A collection that nothing writes says its kind, `shared items: List[Item] = []`; a kind written in the program says what it holds, `List[Item]` and not `List`, `Map[Text, Int]` and not `Map[Text]`; and a query names the kind of its rows, `db.query[Row]("select ...")`, since what it gives is whatever the SQL selects, and its rows are checked against it. When the compiler knows the kind, `check --fix` writes it: the result of an effect or a pure as its body gives it, `List[Int]` for `List` and `Option[List[Int]]` for `Option[List]`, and the record of a query whose fields are the columns it selects.

What a function is given, `|row| row.open`, has the kind the place it stands in asks for, `rows.filter(...)` or a parameter `keep: pure(Item) -> Bool`. A function a `let` names stands in no such place, and says it: `let open = |row: Item| row.open`.

```sky wrong
record Item {
  id: Id
  label: Text
}

shared items = []

pure listed(id: Id) -> Bool { items[id] is some }
```

```sky
record Item {
  id: Id
  label: Text
}

shared items: List[Item] = []

pure listed(id: Id) -> Bool { items[id] is some }
```

A record or an enum that takes kinds is written with one for each, `Page[Item]`: `Page` alone does not say what it holds, and `Page[Int, Text]` says a kind too many; an amount is of a currency, `Money[eur]`. A pure that asks its kind for something, `total[T: Shape]`, is that of the kind it is given, so `total([])`, a list of nothing in particular, says which: `var none_yet: List[Circle] = []` before it.

## any-kind

A kind that a declaration takes, the `T` of `pure best[T](rows: List[T])`, asked for more than every kind has, or given what is none ([kinds that are taken](reference.md#kinds-that-are-taken)). A value of any kind is kept, given, put in a list, and compared with `==`. It has no field, no method, no order, and no words of its own, since some kind has none: `T has no field price` and `cannot order T and T` are the same mistake.

- **`a text shows a value, and T may be a kind that is none`.** Take what only some kinds do as a function, `words: pure(T) -> Text`, and whoever calls says it: `line("price", cents, |n| "{n} cents")`.
- **`cannot order T and T`.** A kind asks for what the language says of some of them, `T: Ordered`, `T: Number`, `T: Shown`, `T: Key`, and is then used only with those ([interfaces](reference.md#interfaces)).
- **`T is the kind of a value, and here it would be pure(Int) -> Int`.** A kind taken stands for the kind of a value. A function and a secret are none, and a pure that is given one says so: `f: pure(T) -> Int`.
- **`a call does not say the kinds that best takes`.** What it is given says them, and so does the kind asked for where it is: `var none_yet: List[Int] = []` before it, and not `best[Int]([])`.
- **`only a record, an enum, and a pure take kinds`.** What an effect is given comes from outside, and is read by the kind it says.
- **`Nest comes back to itself with List[T] as T, longer each time`.** Each `Nest[T]` would hold a `Nest[List[T]]`, and that one a `Nest[List[List[T]]]`, with no end to the kinds. What grows is a value: hold a `List[Nest[T]]`, or a value of an enum that holds itself. A pure that asks its kinds for something is one pure for each, so it comes back to itself with the kind it has, in its own lines and through an implementation's: with a longer one each time, `total would be for a kind made of more than 256 kinds`.
- **`total is one too many`.** A program has 10,000 pures at most that are made for a kind each. Pures that call one another, each with a few more kinds, multiply them: ask nothing of a kind where a function given says it.

```sky wrong
pure line[T](name: Text, value: T) -> Text { "{name}: {value}" }
```

```sky
pure line[T](name: Text, value: T, words: pure(T) -> Text) -> Text { "{name}: {words(value)}" }

pure price(cents: Int) -> Text { line("price", cents, |n| "{n} cents") }
```

## interface

An interface that is not said as one, or a kind that is said to have one and does not do what it asks for ([interfaces](reference.md#interfaces)). An interface is a name and the pures it asks for, each given the value itself first, `self`. An implementation gives each of them once, for one kind, as the interface asks for it, and a kind has an interface in one way in the whole program.

- **`area of Circle is not as Shape asks for it`.** What it is given and gives is the interface's to say, with `Self` for the kind: the help writes it for this kind. Its parameters may have other names.
- **`Shape asks Circle for scaled too`, `Shape asks for no pure size`.** Each pure asked for is given, and nothing else: a pure that no interface asks for is written beside the implementation, `pure size(circle: Circle)`.
- **`Shape is implemented for Circle twice`.** Another module of the program, or a package it uses, says it already, on the line the help names.
- **`Group takes one kind, and Shape is implemented for every Group, whatever it holds`.** Say the kinds, `implement Shape for Group[T]`, and what is asked of them, `Group[T: Shape]`.
- **`Option holds a value or none, and has no interface of its own`.** Test it first, and use what it holds.
- **`Text has a method length already, so x.length() would be one of two`.** Give the pure of the interface another name.
- **`Shape is an interface, what a kind can do, and no kind itself`.** Take any kind that has it, `pure name[T: Shape](x: T)`. A list of values of several kinds is a list of an enum, `enum Figure { Round(Circle), Square(Float) }`.
- **`Key is of the language, which says the kinds that have it`.** `Ordered`, `Key`, `Shown`, and `Number` are of the language's own kinds. A record is put in order by one of its fields, which a function says, `|item| item.price`.

```sky wrong
interface Shape {
  pure area(self) -> Float
  pure scaled(self, by: Float) -> Self
}

record Circle { radius: Float }

implement Shape for Circle {
  pure area(self) -> Float { self.radius * self.radius * 3.14159 }
}
```

```sky
interface Shape {
  pure area(self) -> Float
  pure scaled(self, by: Float) -> Self
}

record Circle { radius: Float }

implement Shape for Circle {
  pure area(self) -> Float { self.radius * self.radius * 3.14159 }
  pure scaled(self, by: Float) -> Self { Circle { radius: self.radius * by } }
}
```

## lacks-interface

A kind given where one that has an interface is asked for ([interfaces](reference.md#interfaces)). `pure total[T: Shape](all: List[T])` is of the kinds that say how they are a `Shape`, and the help writes what this one would say. When the kind given holds others, the mistake names the one in it that has none: a `Group[Int]` is a `Shape` when an `Int` is.

- **`T of total is a kind that has Shape, and T has none`.** The pure that calls takes any kind too: ask it for the same, `pure both[T: Shape](...)`.
- **`T of largest is a kind that has Ordered, and Item has none`.** An interface of the language is of its own kinds only: give what sorts a function, `|item| item.price`, or a list of what is put in order.
- **`Plot has area by Shape and by Land, and this says neither`.** Two interfaces that the file has ask for one name: write the one that is meant, `Shape.area(plot)`.
- **`Shape is private to its file, so these have it and no other kind: Circle, Square`.** A pure that is exported and asks for an interface that is not is of the kinds its file chose. `export interface Shape` lets another file say how a kind of its own has it.
- **`nothing says which kind T of total is here, which is to have Shape`.** A list that holds nothing yet is of no kind, and which pure to call is known by the kind: say it, `var all: List[Circle] = []`.

```sky wrong
interface Priced {
  pure price(self) -> Int
}

record Room { nightly: Int }

pure total[T: Priced](all: List[T]) -> Int { all.sum(|one| one.price()) }

pure stay(rooms: List[Room]) -> Int { total(rooms) }
```

```sky
interface Priced {
  pure price(self) -> Int
}

record Room { nightly: Int }

implement Priced for Room {
  pure price(self) -> Int { self.nightly }
}

pure total[T: Priced](all: List[T]) -> Int { all.sum(|one| one.price()) }

pure stay(rooms: List[Room]) -> Int { total(rooms) }
```

## domain

Rows that are one thing, an order with its lines, are one domain: `record Line of Order` says each line belongs to an order, by a field the compiler adds, `order`, and an effect that works in an order's domain says so, `locks orders[order]`. In it, `lines` are that order's lines, and a line it makes is the order's, which the server fills. Rows of a domain are reached through it: an effect of no domain, or of another, reaches no line, and nothing holds the lines or the orders whole, which are each on the node of their root; a replica reads them all. An effect that makes an order writes its first lines with it, each with a new `Id` and built in the effect, `Line { id: l, order: o, ... }`, saying `order: o`, the `Id` made for the order; a line a pure built, or one of an order that was there, is not written so. The field is written there and nowhere else, so `lines[id].order <- other` is a mistake: a line is made again in its order's domain. An order is dropped in its domain, `drop orders[order]` in an effect that locks it, which takes its lines with it.

```sky wrong
record Order {
  id: Id
  total: Int
}

record Line of Order {
  id: Id
  price: Int
}

shared orders: List[Order] = []
shared lines: List[Line] = []

effect add_line(order: Id, price: Int) {
  allow anyone
  let id = Id.new()
  lines[id] <- Line { id: id, order: order, price: price }
}
```

```sky
record Order {
  id: Id
  total: Int
}

record Line of Order {
  id: Id
  price: Int
}

shared orders: List[Order] = []
shared lines: List[Line] = []

effect add_line(order: Id, price: Int) locks orders[order] {
  allow anyone
  let id = Id.new()
  lines[id] <- Line { id: id, price: price }
  if orders[order] is some(o) {
    orders[order] <- Order { id: order, total: o.total + price }
  }
}
```

## migrate-reads

A step of a `migrate` reads the row as it was, which the program no longer declares. It says what changed ([a record that changes](reference.md#a-record-that-changes)), and the first step says the fields it reads that the record no longer has, with their kinds as the log holds them, `migrate Order 1 -> 2 (price: Int) { total: price eur }`; a later step reads what the step before it made, and says nothing.

- **`the first step of a migration of Order says the fields it reads, with their kinds: price`.** The step, or one after it, reads a field that the record does not have now. The kind is the one the log holds, which `skelpy check --log` says.
- **`migrate Order 2 -> 3 leaves note as it was, and the step before it makes no note`.** The field is new: the step says what it starts as.
- **`a step of a migration of Order before the last is a record literal`.** Such a step says what changed, or the whole record as it was at its version, `Order { ... }`, with an `if` inside a field.
- **`a step of Order that says only what changed is written in the file of the record`.** The fields it leaves are the record's.

A field that was a person's is said so, `personal note of owner: Text`, as a parameter of an effect is, and a step gives it to no one else: it writes it, and what it makes from it, into a personal field of the same person, and a step before the last keeps the field that says whose it is. A log that holds a person's value the step reads as no one's is refused, with what to write. When a log holds rows of a record that changed without a step, opening it says the step to write.

```sky wrong
record Order {
  id: Id
  total: Money[eur]
}

migrate Order 1 -> 2 { total: price eur }

shared orders: List[Order] = []
```

```sky
record Order {
  id: Id
  total: Money[eur]
}

migrate Order 1 -> 2 (price: Int) { total: price eur }

shared orders: List[Order] = []
```

## row-key

A collection is read and written by the id of a row, and a row is a record with an `id`. A list that is not shared is read by a position too, `steps[0]`, and a shared one never, since a position moves when someone else writes it. So a value kept by an `Id` is a field of a record. A table that stays small may be a map instead, `shared seen: Map[Id, Time] = [:]`, which is one value, written whole: `seen <- seen.with(caller, now)`.

```sky wrong
shared seen = []

effect visit() {
  allow anyone
  seen[caller] <- now
}
```

```sky
record Visit {
  id: Id
  at: Time
}

shared seen: List[Visit] = []

effect visit() {
  allow anyone
  seen[caller] <- Visit { id: caller, at: now }
}
```

## option-not-tested

A row read by its id may not be there, `orders[id]`, and so may a field of it: the value is an `Option`. It is tested with `is some` before it is used, and `is some(found)` names what is there. `orders[id].total.default(0)` gives another value in its place, `match` says what to do in each case, and `?` ends a pure that gives an `Option` too ([question-mark](#question-mark)).

A condition does not take an `Option` either, `allow admins[caller]` of a `Map[Id, Bool]`: `some(false)` is there, and would let in whom the program keeps out. `admins[caller] is some(held) and held` asks for what it holds, and `admins[caller] is some` whether there is one.

Two `Option`s are not compared, `order.owner == orders[id].owner`: two that are missing would be equal, and a rule would hold of nothing. One side says what is there, `orders[id].owner == some(caller)`, or `is some` tests it first. An `expect` compares two, since a test says what it expects, `none` included.

```sky wrong
record Order {
  id: Id
  total: Int
}

shared orders: List[Order] = []
shared biggest = 0

effect note(id: Id) {
  allow anyone
  biggest <- orders[id].total
}
```

```sky
record Order {
  id: Id
  total: Int
}

shared orders: List[Order] = []
shared biggest = 0

effect note(id: Id) {
  allow anyone
  if orders[id] is some(found) {
    biggest <- found.total
  }
}
```

## missing-case

A `match` has a case for each value of what it matches, so a tag added to an enum is a mistake at each `match` that says nothing of it, and not a program that goes on without it. The mistake names the values left out, and `_ -> ...` takes all of them. A case with an `if` does not count, since it may not hold; a number, a text, and an amount have more values than cases, so the last case of theirs is a name or `_`.

A case no value reaches is a mistake too: the cases before it take what it would.

```sky wrong
enum State {
  Open
  Paid
  Shipped
}

pure label(state: State) -> Text {
  match state {
    Open -> "to pay"
    Paid -> "to send"
  }
}
```

```sky
enum State {
  Open
  Paid
  Shipped
}

pure label(state: State) -> Text {
  match state {
    Open -> "to pay"
    Paid -> "to send"
    Shipped -> "on its way"
  }
}
```

## shape

A shape says what a value holds, and names it, in a case of a `match`, after `is`, in a `let` or a `for`, and in what a function is given ([Shapes](reference.md#shapes)). It does not fit where it is.

- **`some(n) is not a shape of State`.** The value never has that shape. The mistake names the kind the value is of; what an `Option` holds is in its `some`, `some(Paid)`.
- **`(a, b) takes a tuple of 2, and this is (Int, Int, Int)`.** A shape of a tuple says each place, `_` for one that is not wanted.
- **`some(n) may not be what is there, and a name is given to what always is`.** A `let`, a `for`, and a function go on with what they name, so theirs is a shape that always holds: a tuple or a record of names. What may not be there is asked for, `if found is some(n) { ... }`, or is of a `let` that says what is done when it is not, `let some(n) = found else { ... }` ([let-else](#let-else)).
- **`(a, _) takes whatever is there, and asks nothing`.** The other way round: an `is` asks, so its shape is one that may not hold.
- **`is asks for a shape, and 3 is a value`.** One value is compared, `n == 3`. In a shape a value is a part, `pair is (3, _)`.
- **`what is asks of a record is between parentheses`.** `order is (Order { state: Paid })`, since a brace after an `is` opens the block of an `if`.
- **`n is named in a part of a shape that may not be the one that holds`.** What a `|` parts names nothing, since only one of its shapes holds.
- **`n is named twice`.** Each name of a shape, and of what a function is given, is one value's. `(a, b) if a == b -> ...` asks whether two are equal.

```sky wrong
enum State { Open, Paid, Sent(Text) }

record Order {
  total: Int
  state: State
}

pure dues(orders: List[Order]) -> Int {
  var sum = 0
  for Order { total, state: Open } in orders {
    sum = sum + total
  }
  sum
}
```

```sky
enum State { Open, Paid, Sent(Text) }

record Order {
  total: Int
  state: State
}

pure dues(orders: List[Order]) -> Int {
  var sum = 0
  for Order { total, state } in orders {
    if state is Open { sum = sum + total }
  }
  sum
}
```

## pattern

A pattern, `r"\d+"`, says which texts are meant by what they are made of ([Patterns](reference.md#patterns)). It is read when the program is compiled, so a mistake in one is found before it runs, at its place in the pattern.

- **`a ( in a pattern is not closed`.** A sign that means something in a pattern is written with a `\` before it when the character itself is meant: `r"f\(x\)"`, `r"\$\d+"`, `r"1\.5"`.
- **`\q is not an escape of a pattern`.** After a `\` a sign stands for itself, and a letter for what the reference lists, `\d`, `\w`, `\s`, `\b`; no other letter is given a meaning by a guess.
- **`a pattern does not look ahead or behind`.** A pattern is matched in time that grows with the text alone, whatever the pattern and the text, which neither this nor `\1`, what a group took before, can be. Find what is around too, and keep what is wanted in a group: `price.find(r"(\d+) kg")` gives the digits alone. Two rules at once are two questions, `code.matches(r"\w{8,}") and code.contains(r"\d")`.
- **`a place in a pattern is not repeated`.** `^`, `$`, `\b`, and `\B` are between characters, and once there is as good as twice.
- **`a pattern is no value: a method of a text is given one, or a case asks it`.** It is not kept in a field, given to a pure, or made while the program runs, so what a text is held to is always in the program. A pure of the text says it for more places than one, `pure is_code(text: Text) -> Bool { text.matches(r"[A-Z]{3}-\d+") }`.
- **`matches takes a pattern, found Text`,** and **`trim takes no pattern`.** A pattern is written with its `r`, and is of the methods that look for something in a text.
- **`is asks for a shape, and r"\d+" is a pattern`.** One text is asked with `text.matches(r"\d+")`. In a shape a pattern is a part, `pair is (r"\d+", _)`, and a case of a `match`, `r"\d+" -> ...`.

```sky wrong
pure price(line: Text) -> Option[Text] { line.find(r"$(\d+") }
pure is_even(digits: Text) -> Bool { digits.matches("\\d*[02468]") }
```

```sky
pure price(line: Text) -> Option[Text] { line.find(r"\$(\d+)") }
pure is_even(digits: Text) -> Bool { digits.matches(r"\d*[02468]") }

test "what a line says" {
  expect price("tea: $4, in stock") == some("4")
  expect is_even("138") and is_even("7") == false
}
```

## text

A text is written between two `"`, on one line, with a `\` before what would mean something else there. One of several lines, or with many quotes and braces of its own, is written between two `"""`, where each character is as it is written.

- **`a text is not closed on its line`.** A `"` is missing at its end. One inside a text is written `\"`.
- **`\d is not an escape`.** A text knows `\n`, `\r`, `\t`, `\\`, `\"`, `\{`, `\}`, and `\u{e9}`, a character by its number in Unicode. A `\` that is meant is written twice, `"C:\\maps"`, and a pattern has its own quotes, `r"\d+"`, where every `\` stays as it is ([pattern](#pattern)).
- **`a { in a text is not closed`,** and **`a } in a text closes nothing`.** Braces make a hole, which shows a value: a brace that is meant is written `\{` or `\}`. A hole ends on the line of its text.
- **`the """ that closes a text of several lines is not at the end of one`.** The text is the lines between the one that ends with `"""` and the one that starts with it.
- **`a line starts before the """ that closes its text`.** What is before that `"""` is taken away from each line, so that a text may stand as far in as the lines around it. A line that starts before it has less to take away: move it in, or that `"""` out.
- **`a {{ in a text is not closed`.** A brace is a brace between `"""`, and a hole has two, `{{name}}`.
- **`an empty hole`.** A hole shows something: `"{n}"`.
- **`a hole of a text holds no comment`.** Name the value before the text, on a line that has the comment.

```sky wrong
pure folder(name: Text) -> Text { "C:\maps\{name}" }
pure css(name: Text, color: Text) -> Text { ".{name} { color: {color} }" }
pure level(name: Text) -> Text { "{
  "name": {name}
}" }
```

```sky
pure folder(name: Text) -> Text { "C:\\maps\\{name}" }
pure css(name: Text, color: Text) -> Text { """.{{name}} { color: {{color}} }""" }
pure level(name: Text) -> Text {
  """
  {
    "name": "{{name}}"
  }
  """
}

test "what they show" {
  expect folder("north") == "C:\\maps\\north"
  expect css("sea", "teal") == ".sea \{ color: teal \}"
  expect level("Cave").lines() == ["\{", "  \"name\": \"Cave\"", "\}"]
}
```

## let-else

A `let` with an `else` names what may not be there, for the lines after it. When it is not, the lines of its `else` are done, and they leave those lines: with a `return`, in an effect with a `reject` too, and in a loop of a pure with a `continue` or a `break` ([A shape that may not hold](reference.md#a-shape-that-may-not-hold)).

- **`the lines after this let read what it names, and its else goes on to them`.** On some way through them the lines of the `else` come to their end, where the names would be of nothing. A value for that case is a `match`, or `found.default(0)`.
- **`n is given what is there, whatever it is, and an else is of a shape that may not be`.** `let n = found` names the `Option` itself. `let some(n) = found else { ... }` names what it holds.
- **`(a, b) is what is always there, and this else is never reached`,** and `no value is left for this else, as Only(n) takes every one`. Nothing else can be there.
- **`a let with an else is for the lines after it, and this case is one line`.** A case of a `match` that has more lines writes them between braces.
- **`a test goes through all of its lines, and an else of a let leaves them`.** A test says what it holds true, `expect found is some(n) and n == 3`.

```sky wrong
record Row {
  id: Id
  left: Int
}

shared rows: List[Row] = []

effect take(id: Id) {
  allow anyone
  let some(row) = rows[id] else { rows[id] <- Row { id: id, left: 10 } }
  rows[id].left <- row.left - 1
}
```

```sky
record Row {
  id: Id
  left: Int
}

shared rows: List[Row] = []

effect take(id: Id) {
  allow anyone
  let some(row) = rows[id] else { reject "there is no such row" }
  rows[id].left <- row.left - 1
}
```

## tag-values

A tag that holds values is made with one for each place its enum says, and one that holds nothing is written alone. A shape that reads what a tag holds says each place too: a name, a shape, or `_` for one that is not wanted. So a value added to a tag is a mistake at each place that makes it or reads what it holds, and none goes on with the places moved.

- **`Rect holds 2 values, and this says 1`.** The help writes the tag with its places, `Rect(_, _)` where it is read, and with the kinds of what goes there where it is made. `Rect` alone, in a case or after `is`, asks which tag it is, whatever it holds.
- **`Dot holds nothing, and is written alone`.** `Dot`, and not `Dot()`.
- **`Pair is a record, and is made with its fields`.** A record names what it holds, `Pair { left: 1, right: 2 }`.

```sky wrong
enum Shape { Circle(Float), Rect(Float, Float), Dot }

pure area(shape: Shape) -> Float {
  match shape {
    Circle(radius) -> 3.14 * radius * radius
    Rect(side) -> side * side
    Dot -> 0
  }
}
```

```sky
enum Shape { Circle(Float), Rect(Float, Float), Dot }

pure area(shape: Shape) -> Float {
  match shape {
    Circle(radius) -> 3.14 * radius * radius
    Rect(width, height) -> width * height
    Dot -> 0
  }
}
```

## question-mark

`value?` gives what an `Option` or a `Result` holds, and ends the pure or the effect it is in with `none` or `err(why)` when it holds nothing. So what it ends gives an `Option`, or a `Result` with a mistake of the same kind. Where there is no pure and no effect to end, a screen or an `allow`, `value.default(other)` and `match` say what to do instead. In a test it reads what is there, `let shelf = shelves[id]?`, and stops the test when nothing is.

In a function, `|row| row.price?`, it ends the function and not the pure around it, and the function gives the `Option` or the `Result`: `rows.filter_map(|row| row.price)` takes those that are there, and `rows.try_map(price_of)?` ends the pure at the first that is not.

In an effect it stands before the first change. What an effect changed before it ends is kept, so a `?` after a change would keep half of what the effect does; `reject` keeps nothing, and may stand anywhere.

```sky wrong
shared stock = 5

pure taken(qty: Int, left: Int) -> Result[Int, Text] {
  if qty > left { err("sold out") } else { ok(left - qty) }
}

pure left_after(qty: Int, left: Int) -> Int {
  taken(qty, left)?
}
```

```sky
shared stock = 5

pure taken(qty: Int, left: Int) -> Result[Int, Text] {
  if qty > left { err("sold out") } else { ok(left - qty) }
}

pure left_after(qty: Int, left: Int) -> Result[Int, Text] {
  ok(taken(qty, left)?)
}

effect buy(qty: Int) -> Result[Int, Text] {
  allow anyone
  let left = taken(qty, stock)?
  stock <- left
  ok(left)
}
```

## pure-lines

The braces of a pure, of a function, of a branch, and of a case hold lines that work a value out: `let` names a value, `var` one that changes, `if`, `match`, `for`, and `while` hold lines of their own, `return` ends the pure with its value, and `break` and `continue` end a loop or a turn of it. The last line is the value. Lines that could not do this do not compile:

- the last line gives no value, or gives one only sometimes, as an `if` without an `else` does;
- a line that nothing reaches, after a `return` or after an `if` whose branches all leave;
- a value on a line of its own before the last, which does nothing: nothing is changed by working a value out, and `pairs.with(key, value)` is a new map, which `pairs = pairs.with(key, value)` keeps;
- a `let` or a `var` at the end of the lines of a loop, or of a branch that gives no value, which nothing can read: `let sum = sum + x` there makes a new `sum`, and `sum = sum + x` changes the one around it;
- a name that is not a `var` changed, a parameter or a `let`, or a part of one: a `var` is given another value, `order = Order { ..order, total: 3 }`, `pairs = pairs.with(key, value)`;
- a `var` changed inside a value, in what a function gives, or in an `if` that is a part of an expression: those give a value, and the line that takes it changes the `var`;
- a `while` that never ends, `while true` without a `break` or a `return`;
- a pure that takes nothing whose lines stop, at a division by zero or at a call of itself that nothing ends: it is a constant, worked out as the program is compiled, and what stops it then would stop it wherever it is called. The mistake says where it stopped, `rate takes nothing, and stops whenever it is called: division by zero, in rate at line 1`;
- a line of an effect in a pure, a write, a `reject`, an `after`, or `limit` on a `for`, whose turns are counted in a pure; and a line of a pure in an effect, `var` or `while`: an effect changes the state, and calls a pure for what it has to work out. A `return` ends either, and says what it gives when the header does.

```sky wrong
record Line {
  price: Int
  count: Int
}

pure total(lines: List[Line]) -> Int {
  let sum = 0
  for line in lines {
    sum = sum + line.price * line.count
  }
}
```

```sky
record Line {
  price: Int
  count: Int
}

pure total(lines: List[Line]) -> Int {
  var sum = 0
  for line in lines {
    sum = sum + line.price * line.count
  }
  sum
}
```

## function-value

A function, `|n| n * 2` or a pure given by its name, is called, named by a `let` or a `var`, given to a pure whose parameter is one, `keep: pure(Item) -> Bool`, or to a method that takes one, and given back by a pure. It is nowhere else: not in the state, a record, a list, a message, a view, or a text, and not compared. What is kept outlives the program that wrote it, and a function is a part of that program: the next version could not read it. What a program keeps is what the function is made from, a tag of an enum or a number, and a pure makes the function of it.

A function reads what the lines around it name, and does what a pure does and no more, so it reads no secret, publishes nothing with `declassify`, and makes no `Id.new()`: the effect does it on a line before, and the function reads what it named. It is given one value or more, since one that is given nothing is a value.

```sky wrong
enum Sort {
  Cheap
  Dear
}

shared keep: pure(Int) -> Bool = |price: Int| price < 100

pure kept(prices: List[Int]) -> List[Int] { prices.filter(keep) }
```

```sky
enum Sort {
  Cheap
  Dear
}

shared kind: Sort = Cheap

pure keep(sort: Sort) -> pure(Int) -> Bool {
  match sort {
    Cheap -> |price| price < 100
    Dear -> |price| price >= 100
  }
}

pure kept(prices: List[Int]) -> List[Int] { prices.filter(keep(kind)) }
```

## no-allow

Every effect starts with `allow`, and every view and message says who may have it: the compiler does not guess who may change or see something. There is no sure fix, since the answer is a rule of the program. `allow anyone` is a rule too, and the map shows it.

```sky wrong
shared stock = 5

effect restock(n: Int) {
  stock <- stock + n
}
```

```sky
shared stock = 5

effect restock(n: Int) {
  allow caller == operator
  stock <- stock + n
}
```

## screen-reads-collection

A window is never sent a collection: what it shows of the rows comes through a flow, which says the view each row is sent through and how many rows at most. A screen that reads `rows[id]`, `rows.length()`, or a pure that reads the collection does not compile, and neither does an `s-for` over one, `for over notes needs a flow`, nor a test of a relation, `caller in project.members`, which reads the rows of its collection. An `s-for` walks a flow, or a list the window has already: a field of a row, `note.tags`, a `local`, or what a map or a set of the program gives, `prices.entries()`.

```skyview wrong
<!-- app.sky -->
record Note {
  id: Id
  body: Text
}

export shared notes: List[Note] = []

<!-- Page.skyview -->
<skelpy setup screen>
  import app { notes }
</skelpy>

<template>
  <main>
    <p>{notes.count()} notes</p>
  </main>
</template>
```

```skyview
<!-- app.sky -->
record Note {
  id: Id
  body: Text
}

shared notes: List[Note] = []
export shared written = 0

effect write(body: Text) {
  allow anyone
  notes[caller] <- Note { id: caller, body: body }
  written <- written + 1
}

<!-- Page.skyview -->
<skelpy setup screen>
  import app { written }
</skelpy>

<template>
  <main>
    <p>{written} notes</p>
  </main>
</template>
```

## not-in-view

A screen reads only the fields of the views of the flows it reads, and so does what it gives their rows to: a pure, a function, a method of an interface, a component. The mistake names the pure that reads the field, however far inside. A flow filters and sorts only by what its view shows, and a message holds the fields it names and no others. A field that is not there was not sent. The fix may be to add the field to the view, which sends it to everyone the view allows: that is a decision about who sees it, so the compiler does not make it.

```sky wrong
record Order {
  id: Id
  owner: Id
  total: Int
}

view Card(Order) {
  allow anyone
  id
  total
}

shared orders: List[Order] = []

flow recent(orders) as Card limit 10 sort owner
```

```sky
record Order {
  id: Id
  owner: Id
  total: Int
}

view Card(Order) {
  allow anyone
  id
  total
}

shared orders: List[Order] = []

flow recent(orders) as Card limit 10 sort total
```

A pure that takes an `Order` is read with a row of `Card` as long as it reads what `Card` shows. Two rows are the same when every field is, and `Order { ..order, total: 3 }` is an order whole, so `a == b` and a copy want all of them. A field shown only `to` its owner is an `Option` in a row of the view, and in an `Order` is there: a pure that reads it of such rows takes them by the view's name, `pure line(order: Card) -> Text`.

## view-rows

The name of a view is the kind of its rows, for what a window works out: a pure, a prop of a component, an `own` value. A row of it is what the window sees of a record now: it changes when the record does, goes when the record goes, and is part of it. So it is not kept, in a shared value, a field, a `local`, or a presence, and not sent, in what an effect or a screen takes. What is kept is which row it is, by its id, and the row is read where it is needed, by the effect whole, and by the window in its flow.

```sky wrong
record Order {
  id: Id
  total: Int
}

view Card(Order) {
  allow anyone
  id
  total
}

shared orders: List[Order] = []

effect settle(order: Card) {
  allow anyone
  orders[order.id].total <- 0
}
```

```sky
record Order {
  id: Id
  total: Int
}

view Card(Order) {
  allow anyone
  id
  total
}

shared orders: List[Order] = []

effect settle(id: Id) {
  allow anyone
  orders[id].total <- 0
}
```

## window-start

A screen's `local` and its `presence` start on the server, when the window comes to the screen: the arguments of a flow read them there, and an effect sets them. So one starts from what the server has by then and that window may read: a value written in the program, the arguments of the screen, `caller`, a shared value that is no collection, a pure of those, or a name kept before it. It does not start from the rows of a flow, which a window has once it is there, nor from what only the device knows, `offline`, `pending book`, `refusal book`, or a text of a translation.

```skyview wrong
<!-- app.sky -->
record Seat {
  id: Id
  price: Money[eur]
}

view Offer(Seat) {
  allow anyone
  id
  price
}

shared seats: List[Seat] = []

export flow offers(seats) as Offer limit 50

<!-- Page.skyview -->
<skelpy setup screen>
  import app { offers }

  local left = offers.count()
</skelpy>

<template>
  <main>
    <p>{left} seats</p>
  </main>
</template>
```

A `derived` value is worked out in the window, again whenever what it reads changes, and an `own` value starts there and is changed by the window alone.

```skyview
<!-- app.sky -->
record Seat {
  id: Id
  price: Money[eur]
}

view Offer(Seat) {
  allow anyone
  id
  price
}

shared seats: List[Seat] = []

export flow offers(seats) as Offer limit 50

<!-- Page.skyview -->
<skelpy setup screen>
  import app { offers }

  derived left = offers.count()
</skelpy>

<template>
  <main>
    <p>{left} seats</p>
  </main>
</template>
```

## unsaid-refusal

An effect says in its header what it may fail with, `-> Result[Int, Reason]`, and the `err` it gives is told to the window that called it, where a page reads it as `refusal store` ([what a page is told](design/results.md#what-a-page-is-told)). A `Reason` is a value of the program's, and only the page has words for it: one that calls the effect and reads its `refusal` nowhere, in no part of it, would leave a button that does nothing a person can see. So would one that reads it for one reason, `refusal store is some(Full(left))`, and says nothing of the others: the mistake names one it leaves out. An `err` that is a `Text` is said by the window when the page does not, as what a `reject` says is.

```skyview wrong
<!-- app.sky -->
enum Reason { Closed, Full(Int) }

shared used = 0

export effect store(boxes: Int) -> Result[Int, Reason] {
  allow anyone
  if used + boxes > 30 {
    err(Full(30 - used))
  } else {
    used <- used + boxes
    ok(used)
  }
}

<!-- Page.skyview -->
<skelpy setup screen>
  import app { store }
</skelpy>

<template>
  <main>
    <button @click="store(12)">Store a pallet</button>
  </main>
</template>
```

The page says it where the person looks, and a `match` has a case for each reason, so one added to the enum later is a mistake here until it is said too.

```skyview
<!-- app.sky -->
enum Reason { Closed, Full(Int) }

shared used = 0

export effect store(boxes: Int) -> Result[Int, Reason] {
  allow anyone
  if used + boxes > 30 {
    err(Full(30 - used))
  } else {
    used <- used + boxes
    ok(used)
  }
}

<!-- Page.skyview -->
<skelpy setup screen>
  import app { store }
</skelpy>

<template>
  <main>
    <button @click="store(12)">Store a pallet</button>
    <p s-if="refusal store is some(why)" role="alert">
      {match why { Closed -> "The store is closed", Full(left) -> "Only {left} more fit" }}
    </p>
  </main>
</template>
```

## unread-err

An effect that gives a `Result` may not have done what was asked of it, and its `err` says so. A line that calls one and reads nothing of what it gives would go on as if it had, so it does not compile. Only an effect is asked this: a test that calls one on a line of its own stops there when an `err` comes, and a window tells it on its page (`unsaid-refusal`).

```sky wrong
shared used = 0
shared sent = 0

effect store(boxes: Int) -> Result[Int, Text] {
  allow anyone
  if used + boxes > 30 { return err("only {30 - used} more fit") }
  used <- used + boxes
  ok(used)
}

effect deliver(boxes: Int) -> Result[Int, Text] {
  allow anyone
  store(boxes)
  sent <- sent + 1
  ok(sent)
}
```

A `?` ends the effect that calls with the same `err`, when it gives one of that kind. A `match` says what follows of each, and `let _ = store(boxes)` that an `err` changes nothing here.

```sky
shared used = 0
shared sent = 0

effect store(boxes: Int) -> Result[Int, Text] {
  allow anyone
  if used + boxes > 30 { return err("only {30 - used} more fit") }
  used <- used + boxes
  ok(used)
}

effect deliver(boxes: Int) -> Result[Int, Text] {
  allow anyone
  store(boxes)?
  sent <- sent + 1
  ok(sent)
}
```

## two-rows

An effect is one transaction on one row. One that writes two rows, or reads one and writes another, is two transactions, and does not compile. The second becomes a message with `after`, a key, and an `else` that undoes the first if the second is refused; `then` says what follows when it is taken.

Two rows may be one transaction when the effect holds the collection of one of them whole, `effect move(from: Id, to: Id, amount: Int) locks accounts`: a transfer that must never be seen half done. The calls that hold a collection run one after another, and on many nodes it is kept on one of them with what it is written with, so this is for a collection that is written seldom, or whose sum is the point.

```sky wrong
record Slot {
  id: Id
  left: Int
}

record Booking {
  id: Id
  slot: Id
}

shared slots: List[Slot] = []
shared bookings: List[Booking] = []

effect book(slot: Id) {
  allow anyone
  bookings[caller] <- Booking { id: caller, slot: slot }
  if slots[slot] is some(found) {
    slots[slot].left <- found.left - 1
  }
}
```

```sky
record Slot {
  id: Id
  left: Int
}

record Booking {
  id: Id
  slot: Id
}

shared slots: List[Slot] = []
shared bookings: List[Booking] = []

effect book(slot: Id) {
  allow anyone
  bookings[caller] <- Booking { id: caller, slot: slot }
  after 0.ms take(slot) key caller else undo(caller)
}

effect take(slot: Id) {
  allow caller == clock
  if slots[slot] is some(found) {
    if found.left < 1 {
      reject "full"
    }
    slots[slot].left <- found.left - 1
  }
}

effect undo(who: Id) {
  allow caller == clock
  drop bookings[who]
}
```

## must-lock

An effect that walks every row of a collection, with `filter`, `count`, or `sum`, reads the rows of a relation, `caller in project.members`, or writes the collection whole, says so with `locks` in its header: it then holds the whole collection, and no other call changes it meanwhile. So does one that writes a row that is not found by what it is given: `caller`, a parameter, or a part of one, `seats[move.seat]`, `seats[pair.0]`, and what an `Option` holds, `let some(id) = seat else { return }`, say which row it is before the call runs, and the `Id` of the first of a list does not.

```sky wrong
record Seat {
  id: Id
  taken: Bool
}

shared seats: List[Seat] = []
shared free = 0

effect recount() {
  allow caller == operator
  free <- seats.count(|s| not s.taken)
}
```

```sky
record Seat {
  id: Id
  taken: Bool
}

shared seats: List[Seat] = []
shared free = 0

effect recount() locks seats {
  allow caller == operator
  free <- seats.count(|s| not s.taken)
}
```

## crossing

A message to another effect, `after ... key k else undo(k)`, is sent once, by its key, and says what runs if it is refused, or `else nothing` when there is nothing to do then. The key is a literal, `caller`, a parameter, or a fresh `Id` from `let k = Id.new()`. `then` follows a message that is taken, so it needs the key too. What is sent so is a call of an effect, or a write to a database, `shop.exec("insert ...", a)`: a model or a service is asked by an effect that takes its secret, and the message runs that effect.

```sky wrong
shared n = 0

effect ask() {
  allow anyone
  after 0.ms take() key caller
}

effect take() {
  allow caller == clock
  n <- n + 1
}
```

```sky
shared n = 0

effect ask() {
  allow anyone
  after 0.ms take() key caller else refused()
}

effect take() {
  allow caller == clock
  n <- n + 1
}

effect refused() {
  allow caller == clock
}
```

## personal-leak

A personal value goes only where its person is known: into a field marked `personal` of that person, to the window of that person through a view, or to an effect that takes it as that person's. It is not shown in a refusal, is not written to a database, where `forget` could not clear it, and is never the key of a message, which the log keeps as a text: key by an `Id`. What an effect that a [gate](reference.md#forms) runs gives back is sent to the system that sent the message, so it holds no record with a person's field: give back an `Id`. What an effect files as a person's from a message is declared so where the message is taken, `file(who: Id, personal name of who: Text)`.

A condition says what it read by what it does. The caller's own value may refuse, write, and give a result; someone else's decides only what is that person's: a branch on it writes a personal field of theirs, and nothing that others see, in the effect or in one it calls. Four things are right in its place: write a personal field of the same person; decide by what is not personal; publish a total with `declassify`; or let the person call the effect, whose own value it then is. The rule is the point of the language; mend where the value goes, and never take the `personal` mark away to make the mistake go.

A function reads the state when it is called. One that reads a person's value in a collection is not called once rows of it were written whole, since the row it reads may be someone else's by then: make it after the write, or work out before it what it gives, `let note = read(1)`.

```sky wrong
record Profile {
  id: Id
  personal phone of id: Text
}

shared profiles: List[Profile] = []
shared last = ""

effect save(personal phone of caller: Text) {
  allow anyone
  profiles[caller] <- Profile { id: caller, phone: phone }
  last <- phone
}
```

```sky
record Profile {
  id: Id
  personal phone of id: Text
}

shared profiles: List[Profile] = []
shared saved = 0

effect save(personal phone of caller: Text) {
  allow anyone
  profiles[caller] <- Profile { id: caller, phone: phone }
  saved <- saved + 1
}
```

## secret

A secret, a key or a connection, is never stored, shown, compared, or combined: it is used by the effect that takes it as a parameter, `db: secret`, to query, write, or verify.

- **`pay uses the secret bank and does not ask for it`.** What an effect reaches outside is said where it is declared, `effect pay(bank: secret, cents: Int)`, as what it locks is. The server gives it, so a call does not pass it: `pay(300)`. `skelpy check --fix` writes it.

```sky wrong
secret pin = env("PIN")

shared copy = ""

effect keep(pin: secret) {
  allow caller == operator
  copy <- pin
}
```

```sky
secret pin = env("PIN")

shared opened = false

effect open(pin: secret, typed: Text) {
  allow anyone
  if pin.verify(typed) {
    opened <- true
  }
}
```

## screen-address

A screen has an address, which the browser shows and keeps in its history: `go Detail(id)` is at `/Detail/<id>`, and a reload or a link opens it. What a screen takes is written in its address, so it takes only what an address holds: an `Id`, a number of any kind, a `Text`, a `Bool`, a `Money`, or a tag of an enum. It takes nothing that is a person's or a secret, since a browser keeps its history and sends it on. Its address is never a path the server answers itself, since a screen's name starts with a capital letter and those paths in lower case.

A screen that would take a row takes its `Id`, and finds the row in a flow it reads.

```skyview wrong
<!-- app.sky -->
export record Order {
  id: Id
  total: Int
}

<!-- Detail.skyview -->
<skelpy setup screen>
  import app { Order }
  params(order: Order)
</skelpy>

<template>
  <main>
    <p>{order.total}</p>
  </main>
</template>
```

```skyview
<!-- app.sky -->
record Order {
  id: Id
  total: Int
}

shared orders: List[Order] = []

view Card(Order) {
  allow anyone
  id
  total
}

export flow all_orders(orders) as Card limit 20

<!-- Detail.skyview -->
<skelpy setup screen>
  import app { all_orders }
  params(order: Id)
</skelpy>

<template>
  <main>
    <div s-for="o in all_orders key o.id">
      <div s-if="o.id == order">
        <p>{o.total}</p>
      </div>
    </div>
  </main>
</template>
```

## bounded-for

A `for` in an effect walks a list the effect holds, at most as many items as its `limit`, from 1 to 100. For each item it sends a message, refuses, makes a name, asks, or writes the row the effect writes anyway. A row that belongs to the item is another row: a message writes it, with a key made from the item, so each item is one intention that runs once. That is once for the item, however often the `for` runs: what goes each time, as what a job of `every` sends each row, has for its key an `Id` made in the `for`, `let sent = Id.new()`, or no key.

```sky wrong
record Line {
  id: Id
  product: Id
  qty: Int
}

record Cart {
  id: Id
  lines: List[Line]
}

record Product {
  id: Id
  stock: Int
}

shared carts: List[Cart] = []
shared products: List[Product] = []

effect checkout() {
  allow anyone
  if carts[caller] is some(cart) {
    for line in cart.lines limit 20 {
      products[line.product].stock <- 0
    }
  }
}
```

```sky
record Line {
  id: Id
  product: Id
  qty: Int
}

record Cart {
  id: Id
  lines: List[Line]
}

record Product {
  id: Id
  stock: Int
}

shared carts: List[Cart] = []
shared products: List[Product] = []

effect checkout() {
  allow anyone
  if carts[caller] is some(cart) {
    for line in cart.lines limit 20 {
      after 0.ms take(line.product, line.qty) key line.id else short(caller)
    }
  }
}

effect take(product: Id, qty: Int) {
  allow caller == clock
  if products[product] is some(p) {
    if p.stock < qty {
      reject "not enough"
    }
    products[product].stock <- p.stock - qty
  }
}

effect short(who: Id) {
  allow caller == clock
  reject "short"
}
```

## bound

A bound the program writes is out of the range the language keeps. Each commit, window, and wait has a bound, and a program writes its own where it applies: how many rows a window holds of a flow, `limit 500`, from 1 to 1000; how much an effect's commit writes, `commits 256.kib`, from 1.kib to 1.mib; how long a call waits behind another, `waits 5.s`, up to 10.s; how many steps the pures of a call take, `steps 50_000_000`, from 1_000 to 100_000_000; how long a model or a service is waited for, `waits 30.s` after its secret, up to 5.min and 1.min; how many rows a `declassify` counts at least, `declassify(total, 10)`, from 3 to 1000000; how long a gate keeps its keys, `keep 90.days`, from a day to a year; and how long the log keeps what holds nothing of a person's, thirty days at least. Without a number the bound is the language's: 100 rows, 64.kib, 1.s, 10_000_000 steps, 1.min for a model and 10.s for a service, 5 rows. A ceiling keeps the machine for every caller, and a window from holding a whole table, and a loop that does not end from holding every other call; a floor keeps a person from being read back out of a total, or a message sent again from running twice. The mistake points at the number, every number out of its range in an item is said, and `skelpy check --fix` writes the nearest number in range in its place. `skelpy map` says the bounds each effect, flow, and secret has.

What a `shared` starts as is worked out as the program is compiled, within 10_000_000 steps, and one that takes more is said there.

```sky wrong
record Order {
  id: Id
  total: Int
}

view OrderRow(Order) {
  allow anyone
  id
  total
}

shared orders: List[Order] = []

flow all(orders) as OrderRow limit 100000
```

```sky
record Order {
  id: Id
  total: Int
}

view OrderRow(Order) {
  allow anyone
  id
  total
}

shared orders: List[Order] = []

flow all(orders) as OrderRow limit 1000
```

## replica-kind

A value read from a replica is of the kind `Replica[T]`: a copy that may be old. It is read, shown, and written into a row like any value, and what is made from it is a copy too. It is never taken for the value it copies: no operator has the copy on one side and that value as it is now on the other, and the copy is not written back into it. A pure or a function that is given one of the two is held to it as well: `same(listed)`, with `pure same(n: Int) -> Bool { n == price }`, does not compile. An effect that takes a copy says so, `n: Replica[Int]`, since a message may bring it long after it was read; such a parameter is a copy of a value it does not name, so it is not written into, compared with, or combined with any value that has a replica. A row and a shared value hold what is written into them, so `Replica[...]` is the kind of a parameter.

```sky wrong
shared price = 5
replica listed of price = 5

effect quote(intent: Text) reads listed {
  allow anyone
  after 0.ms apply(listed) key intent else apply(listed)
}

effect apply(n: Int) {
  allow caller == clock
  price <- n
}
```

```sky
shared price = 5
replica listed of price = 5
shared quoted = 0

effect quote(intent: Text) reads listed {
  allow anyone
  after 0.ms apply(listed) key intent else apply(listed)
}

effect apply(n: Replica[Int]) {
  allow caller == clock
  quoted <- n
}
```

## replica-read

A replica is a copy that may be old, and an effect that reads one says so in its header: `reads catalog[product]` for the row it reads, by a parameter or `caller`, or `reads catalog` for all of it, which a pure that reads the replica reads too. Reading a copy takes no lock and is not a second row, so the effect writes its own row beside it. The map says what each effect reads of a copy, and the event keeps the position of the log it read the copy at. A replica the effect writes itself is current to it and is not said. A `reads` names a replica the effect reads, and only one.

```sky wrong
record Product {
  id: Id
  price: Int
}

record Cart {
  id: Id
  total: Int
}

shared products: List[Product] = []
replica catalog of products = []
shared carts: List[Cart] = []

effect add(product: Id) {
  allow anyone
  if catalog[product] is some(p) {
    carts[caller] <- Cart { id: caller, total: p.price }
  }
}
```

```sky
record Product {
  id: Id
  price: Int
}

record Cart {
  id: Id
  total: Int
}

shared products: List[Product] = []
replica catalog of products = []
shared carts: List[Cart] = []

effect add(product: Id) reads catalog[product] {
  allow anyone
  if catalog[product] is some(p) {
    carts[caller] <- Cart { id: caller, total: p.price }
  }
}
```

## replica-field

A field of a view may be read from a row of a replica, a copy that may be old: `price = catalog[product].price`. The row is found by a field the view shows, an `Id`; what is read is a field that a view of the replica's record shows to `anyone`; and the window receives it as an `Option`, since the copy may have no such row. Which rows a window gets, and their order, never depend on an old copy, so a flow does not filter or sort by such a field.

```sky wrong
record Product {
  id: Id
  price: Int
}

record Line {
  id: Id
  product: Id
  qty: Int
}

shared products: List[Product] = []
replica catalog of products = []
shared lines: List[Line] = []

view ProductCard(Product) {
  allow anyone
  id
  price
}

view LineRow(Line) {
  allow anyone
  id
  product
  qty
  price = catalog[product].price
}

flow by_price(lines) as LineRow limit 50 sort price
```

```sky
record Product {
  id: Id
  price: Int
}

record Line {
  id: Id
  product: Id
  qty: Int
}

shared products: List[Product] = []
replica catalog of products = []
shared lines: List[Line] = []

view ProductCard(Product) {
  allow anyone
  id
  price
}

view LineRow(Line) {
  allow anyone
  id
  product
  qty
  price = catalog[product].price
}

flow by_qty(lines) as LineRow limit 50 sort qty
```

## screen-total

A sum, a count, or a mean of a flow on a screen is worked out on the server over every row of the flow that the window may see, and the window receives the one value. So it reads what the flow's view shows of a row, and nothing personal, neither itself nor through a pure or in a row it finds, and besides the row, and in the arguments of the flow, only what the window holds: its parameters, its locals, the shared values, and `caller`. A row of a `for` around it is not one of those, since the server works the total out once for the window.

```skyview wrong
<!-- app.sky -->
record Order {
  id: Id
  owner: Id
  total: Int
}

shared orders: List[Order] = []

view OrderRow(Order) {
  allow anyone
  id
  total
}

export flow recent(orders) as OrderRow limit 20

<!-- Shop.skyview -->
<skelpy setup screen>
  import app { recent }
</skelpy>

<template>
  <main>
    <p>{recent.count(|o| o.owner == caller)} are mine</p>
  </main>
</template>
```

```skyview
<!-- app.sky -->
record Order {
  id: Id
  owner: Id
  total: Int
}

shared orders: List[Order] = []

view MyOrder(Order) {
  allow owner == caller
  id
  total
}

export flow mine(orders) as MyOrder limit 20

<!-- Shop.skyview -->
<skelpy setup screen>
  import app { mine }
</skelpy>

<template>
  <main>
    <p>{mine.count()} are mine</p>
  </main>
</template>
```

## owned-field

A field a view lists `to` a person, `note to author`, reaches the window of the person that field of the row names, an `Id`, and every other window receives it empty, so a screen reads it as an `Option`. Which rows a window gets, their order, and a total of them would tell the other windows something of it, so a flow does not filter or sort by it and a total does not read it. When every window that gets a row reads the field in it, there are no others to tell: `allow caller == author` in the view, or `allow caller in clinic.team` for a field `to clinic.team`, and the flow sorts and searches by it. So does a `personal` field in a flow whose rows are all the window's own person's, `where owner == caller and ...`. A personal field already reaches its subject, and is listed `to` someone else only in a view that says a purpose it is kept for, `name to teacher`; `to` its own subject it is listed as it is.

```sky wrong
record Post {
  id: Id
  author: Id
  title: Text
  note: Text
}

shared posts: List[Post] = []

view PostRow(Post) {
  allow anyone
  id
  title
  note to author
}

flow by_note(posts) as PostRow limit 20 sort note
```

```sky
record Post {
  id: Id
  author: Id
  title: Text
  note: Text
}

shared posts: List[Post] = []

view PostRow(Post) {
  allow anyone
  id
  title
  note to author
}

flow by_title(posts) as PostRow limit 20 sort title
```

## test-values

A test for more values than one says so after its name, and names each: `for all (...)` chooses some, of a kind, `boxes: Int`, or of a list, `size in 1..20`, and `for each (...)` goes through lists, `size in [1, 12]`, which is what a `bench` takes. They are chosen before the test starts, so a list and a `where` are worked out from values and pures: they read no `shared` value, no secret, and nothing that an effect does. A value that a program makes only as it runs, a function or a `Replica`, is chosen for no test: the test takes what it is worked out from, and works it out on a line of its own ([for all](reference.md#a-test-for-all-the-values-of-a-kind), [for each](reference.md#a-test-for-each-of-some-values)).

```sky wrong
shared room = 12

pure needed(items: Int, size: Int) -> Int {
  (items + size - 1) / size
}

test "the boxes hold every item" for all (items in 0..room) {
  expect needed(items, room) * room >= items
}
```

```sky
shared room = 12

pure needed(items: Int, size: Int) -> Int {
  (items + size - 1) / size
}

test "the boxes hold every item" for all (items in 0..1000, size in 1..50) {
  expect needed(items, size) * size >= items
}
```

## test-state

A test says what the state starts from on its first lines, `stock = 0`, before it calls an effect; from then on, only the effects it calls change the state, as on a server. A test does not write the state with `<-`, and a `stock =` after a call is refused, since the log the test is read back from would not hold it.

```sky wrong
shared stock = 10

effect buy() {
  allow anyone
  if stock < 1 {
    reject "sold out"
  }
  stock <- stock - 1
}

test "a buy is refused when nothing is left" {
  session anna
  stock <- 0
  buy() as anna
  expect reject "sold out"
}
```

```sky
shared stock = 10

effect buy() {
  allow anyone
  if stock < 1 {
    reject "sold out"
  }
  stock <- stock - 1
}

test "a buy is refused when nothing is left" {
  session anna
  stock = 0
  buy() as anna
  expect reject "sold out"
  expect stock == 0
}
```

## test-line

A line that only a test holds, or that a test does not. `session`, `close session`, `database`, `expect`, `at`, `queue`, `gate`, and what another system answers are lines of a test, which says what happens around the program; an effect is given its database and its services by who runs it. A test holds no `allow`, and no value on a line of its own, which nothing would read: `expect` checks it, and a `?` after it, `shelves[id]?`, says that it is there. Nor does it hold what a call does once it commits, `tell`, `after`, `stop`, and `forget`, as a test is no call: it calls the effect that does.

What a model or a service answers a test is said as the program asks it, `helper.ask(_) -> "..."`, `bank.get("/rate") -> 7`, `bank.post("/charges", _) -> "taken"`, each `_` standing for whatever is sent. The answer is a text, a value sent as JSON, `status 402`, from 400 to 599, or `nothing`. A database is given its tables, `database shop "create table ..."`, and a secret of `env` what it holds, `pin = "1234"` ([Tests](reference.md#tests)). `history.of(bank.post("/charges", _))`, how many times it was asked so, is written the same way ([What other systems are asked](reference.md#what-other-systems-are-asked)).

A `for` of a test goes over the whole list, and has no `limit`, which bounds what an effect does. `at` goes on by a length of time, `at 5.min`, or by one that is worked out, or until a time, in parentheses: `at (wait + 1.min)`, `at (booking.start)`. A call is made as a window with a name of its own, `as anna`, or as a person whose `Id` the test holds, `as who`, and a window is closed by the name that `session` gave it. How a call ended is said on the line after it, `expect reject "sold out"`, `expect failure busy`, or in one of several ways, `expect done or reject "sold out"`; a `{_}` in the text is any text, `expect reject "only {_} left"`.

`at once { ... }` makes two calls or more at the same moment, `buy(chess) as anna` and `buy(chess) as bruno`, or a `for` that makes one for each of a list, and holds nothing else. Each says the window that makes it, or is the message of a gate. None reads what another gives, which is known once each has ended: it is read after the block ([Calls made at the same moment](reference.md#calls-made-at-the-same-moment)).

A message of a gate is what the other system sends: one call, of an effect that the gate names, whose caller is the gate, `gate stripe key "evt_1" { paid(4) }`. Two messages are two blocks, each with its key. `queue stock full` names shared state, whose queue it is.

```sky wrong
secret bank = http("https://bank.example.com", env("BANK_KEY")) keeps nothing

effect pay(bank: secret, cents: Int) {
  allow anyone
  let said = bank.post("/charges", cents)
}

test "a card is refused" {
  bank.post("/charges") -> status 402
  pay(500) as anna
  expect failure unavailable
}
```

```sky
secret bank = http("https://bank.example.com", env("BANK_KEY")) keeps nothing

effect pay(bank: secret, cents: Int) {
  allow anyone
  let said = bank.post("/charges", cents)
}

test "a card is refused" {
  bank.post("/charges", _) -> status 402
  pay(500) as anna
  expect failure unavailable
}
```

## bench

A bench measures one block of its lines, `measure { ... }`, which stands among them and in no other block. It holds what the program does, calls of effects, and on its last line a value, which is worked out: what the bench starts from, `cards = 52` or `session anna`, and what other systems answer are said on lines before it, and what is so once it has run, `expect`, on lines after it. A test has no `measure`: `skelpy test` says whether a program is right, and `skelpy bench` how long it takes ([How fast it is](reference.md#how-fast-it-is)).

```sky wrong
shared hands: List[List[Int]] = []

pure sorted(cards: List[Int]) -> List[Int] {
  cards.sort()
}

effect deal(cards: List[Int]) locks hands {
  allow anyone
  hands <- hands + [sorted(cards)]
}

bench "a hand is dealt" {
  measure {
    hands = []
    deal([7, 2, 9]) as anna
    expect hands == [[2, 7, 9]]
  }
}
```

```sky
shared hands: List[List[Int]] = []

pure sorted(cards: List[Int]) -> List[Int] {
  cards.sort()
}

effect deal(cards: List[Int]) locks hands {
  allow anyone
  hands <- hands + [sorted(cards)]
}

bench "a hand is dealt" {
  hands = []
  measure { deal([7, 2, 9]) as anna }
  expect hands == [[2, 7, 9]]
}
```

## effect-in-place

An effect changes the state, so it is not called where a value is read: in an `allow`, a pure, or the middle of an expression. It is called on a line of its own, from a button, or by a message. An effect that waits for a database, a model, or a service is run by a window, `skelpy call`, `after`, or `every`, which can wait for it: another effect, a gate, an `else`, and the `then` of a write to a database cannot, and let `after` run it. Such an effect asks before it writes, since the wait comes before its transaction: an ask of a database, a model, or a service after a write, a drop, or a call of another effect does not compile. Ask first, keep the answer with `let`, and write after.

```sky wrong
shared n = 0

effect bump() -> Int {
  allow anyone
  n <- n + 1
  n
}

effect twice() {
  allow anyone
  n <- bump() + 1
}
```

```sky
shared n = 0

effect bump() {
  allow anyone
  n <- n + 1
}

effect twice() {
  allow anyone
  bump()
  bump()
}
```

## statement

A statement of SQL is a text literal, one statement, with its values as `$1`, `$2` and never inside the text, so no command is built from a value. A query reads, with `query` or `one`; a write is a message, `after 0.ms db.exec(...) key k else failed(k)`. A parameter, and a column of a row, is a number, a `Text`, a `Bool`, an amount, an `Id`, a `Time`, a `Duration`, a `Date`, `Bytes`, a tag, or an `Option` of one: a list, a map, a set, a tuple, a record, and a `Zoned` are not.

```sky fragment
effect find(shop: secret, name: Text) -> List[Product] {
  allow anyone
  shop.query[Product]("select id, name from products where name = '{name}'")
}
```

```sky fragment
effect find(shop: secret, name: Text) -> List[Product] {
  allow anyone
  shop.query[Product]("select id, name from products where name = $1", name)
}
```

## arguments

A call gives as many values as the effect, the pure, the flow, or the screen takes, in the order of its parameters, and the mistake shows them with their kinds, `add(a: Int, b: Int)`; a record names every field it has.

An action that a component is given takes no value: it is called alone, `@click="on_pick"`, and the page that uses the component writes what is done and with what, `<Pad :size="2" @pick="add(2)" />`.

What is asked of a list takes a function or none, and has a name for each: `sort()` puts the values in their own order, and `sort_by(|card| card.rank)` in that of what the function gives of one of them, not of how two compare; so do `min` and `min_by`, `unique` and `unique_by`, and `length()` says how many there are where `count(f)` says of how many `f` is true ([Lists](reference.md#lists)).

```skyview wrong
<!-- app.sky -->
shared total = 0

export effect add(a: Int, b: Int) {
  allow anyone
  total <- a + b
}

<!-- Page.skyview -->
<skelpy setup screen>
  import app { add }
</skelpy>

<template>
  <main>
    <button type="button" @click="add(1)">add</button>
  </main>
</template>
```

```skyview
<!-- app.sky -->
shared total = 0

export effect add(a: Int, b: Int) {
  allow anyone
  total <- a + b
}

<!-- Page.skyview -->
<skelpy setup screen>
  import app { add }
</skelpy>

<template>
  <main>
    <button type="button" @click="add(1, 2)">add</button>
  </main>
</template>
```

## syntax

The text is not read as Skelpy at this place: the mistake says what was expected there and what was found. What other languages write differently is said by name: a kind holds what it holds in brackets, `List[Order]`, and not in `< >`, and the kind of a function starts with `pure`, `pure(Int) -> Bool`, both of which `skelpy check --fix` mends, every one at once; and `expect reject "..."` and `expect failure ...` say how the call on the line before them ended, and take no block. `a && b` is `a and b`, `!a` is `not a`, `a ? b : c` is `if a { b } else { c }`, `elif` is `else if`, `if let some(x) = a` is `if a is some(x)`, a function is `|x| x + 1`, a comment starts with `//`, and a text is between double quotes. `n += 1` and `n--` write a value again whole: `n = n + 1` of a `var`, `n <- n - 1` of a shared value. A `let` and a `var` are of the kind of their value, and may say it, `var total: Int = 0`. The kinds, the values, and the methods of other languages are said so too, `Array`, `String`, `null`, `xs.len()`, and `skelpy check --fix` writes ours for a kind and a value.

A line that works a value out ends where it ends: nothing stands after a value on its line, but who makes a call in a test, before a `?`, `store(id, 2) as anna?`, and three small letters after a number are its currency, `5 eur`, so a name goes on a line of its own. A declaration starts a line too, and so does each line of the setup of a view: `shared stock = 0 shared sold = 0` is two lines.

An action of a view, `@click="light(lamp.id)"`, does one thing: an effect that is called changes all that follows from it, a page tells what became of the call by `pending` and `refusal`, and a `<form>` and a `<button>` each have an action of their own.

`const`, `let`, `var`, and `val` start no item. A value that the whole program reads and nothing changes is a pure, `pure seats() -> Int { 40 }`, and one that effects change is `shared seats = 40`.

What the secret of a model or a service says after its address comes in one order, each once: `keeps nothing` or `forget "/people/{id}"`, then `waits 30.s`, then, of a service, `once by "Idempotency-Key"`, the header of HTTP it reads the key of a post from, which is none the request has for itself, as `Authorization` and `Content-Type` are.

A character that changes the order a line is shown in, U+202A to U+202E and U+2066 to U+2069, is refused wherever it is: whoever reads such a program reads another one than runs.

```sky wrong
record Order {
  id: Id
  total: Int
}

shared orders: List<Order> = []

pure kept(rows: List[Order], keep: (Int) -> Bool) -> Int {
  rows.count(|order| keep(order.total))
}
```

```sky
record Order {
  id: Id
  total: Int
}

shared orders: List[Order] = []

pure kept(rows: List[Order], keep: pure(Int) -> Bool) -> Int {
  rows.count(|order| keep(order.total))
}
```

## keyword

A word of the language is not a name. It starts a value or a line, or goes on from one: `let`, `match`, `in`. The words are listed in the reference, under Keywords, and a field may have any of them for a name. The name of a kind, `Date`, `Map`, or `Text`, is not one either for a record, an enum, a view, or a message: `record Date` is `record Holiday`, and `was Date` after the new name keeps the rows of a log that has them under the old one.

```sky wrong
shared n = 0

effect continue() {
  allow anyone
  n <- n + 1
}
```

```sky
shared n = 0

effect go_on() {
  allow anyone
  n <- n + 1
}
```

## unused-import

An import that nothing in the file uses says something false about the file, so it does not compile. `skelpy dev` says it and runs the program all the same, since the line that will use it may be the next one written. The compiler takes it away when it is a line of its own in a file with no other mistake: `skelpy check --fix`. Beside another mistake, look there first: the name that the import brings may be misspelled. An import is used without being named when the file calls a method of the interface it imports, `room.price()`, and when the module does something by being in the program, `import reminders`: it declares a `shared`, an effect, an `every`, a gate, an invariant, or an `implement`. An import of names of such a module, none of which is used, has no sure edit: it becomes `import reminders`, or goes when another file imports it. A program of many files is shown in the [modules](reference.md#modules) section of the reference; these pages are one file each, so this one shows the form only.

```sky fragment
import billing          // nothing in the file says billing.
```

## private

A declaration is private to its file unless it is written with `export`. Export it from its file, or reach what the file exports instead.

```sky fragment
// orders.sky
pure double(n: Int) -> Int { n * 2 }          // private
export pure doubled(n: Int) -> Int { n * 2 }  // reached as orders.doubled(2)
```

## missing-file

A file that the program names is in its folder: the folder of its `sky.json`, or of its entry when there is none. An `import` names a module by its path from there, `import shop.prices` for `shop/prices.sky`, written with a dot for each folder and without `.sky`; a view names an image, a style, a font, a widget, and its texts by their path from there too, `asset logo = "img/logo.svg"`, whatever folder the view is in. A package is brought by `use`, and not by `import`.

```sky fragment
import shop.prices { price }    // shop/prices.sky, beside sky.json or in a folder of it
use tax { rate }                // the package tax, which skelpy add puts there
```

## import-cycle

Modules do not import each other, directly or through others. What they share goes in a third module that both import; two modules that answer each other do it with `then` on a message, so the one asked imports nothing of the one asking.

A file does not import itself, and nor does a test file the module it is beside: `orders.test.sky` is read as part of `orders.sky`, and has its names as that file does.

```sky fragment
// enrolments.sky imports seats, and seats does not import enrolments:
after 0.ms seats.take(course) key id then admitted(id) else waiting(id)
```

## module-state

Only the effects of a module write the state it declares. Another file reads it, if it is exported, and changes it by calling an effect the module exports.

```sky fragment
// checkout.sky
after 0.ms orders.place(3)       // and not orders.orders[id] <- ...
```

A window calls it as any effect of a module, `<button @click="orders.place(3)">Buy</button>`.

## view-markup

The template of a `.skyview` is HTML with holes, a few attributes Skelpy reads, and nothing that runs code: no `<script>`, no attribute `on...` or `v-...`, and no address in `href` or `src` whose scheme is not `http`, `https`, or `mailto`. Its markup is well made: each element closed by its own tag, one element at the root, an `s-else` after an `s-if`, and only the events `@click`, `@submit`, `@input`, `@change`, and `@enter`. A view acts by its actions, which the server checks; anything else on the page would act on a person's behalf without them. A control bound by `s-model` names a `local` or an `own` value, or a field of the record one holds, `s-model="draft.item"`, and nothing worked out. It gives one value: a radio says which one it stands for, `value="Small"`, and a `<select multiple>` and an input of a file, which give none or many, are not bound.

```skyview wrong
<skelpy setup screen>
  local open = false
</skelpy>

<template>
  <main>
    <button onclick="open = true">More</button>
  </main>
</template>
```

```skyview
<skelpy setup screen>
  local open = false
</skelpy>

<template>
  <main>
    <button @click="open = true">More</button>
  </main>
</template>
```

## view-import

A view is found by its file: a view imports another as `import ui.Card`, used as `<Card>`, and sees the views of its own folder without an import. Two views do not have one name, since a screen's name is its address. A `.sky` module does not import a view, since the data does not depend on how it is shown, and a view belongs to a program, a folder with a `sky.json`.

```skyview wrong
<!-- ui/Badge.skyview -->
<skelpy setup>
  props(label: Text)
</skelpy>

<template>
  <span class="badge">{label}</span>
</template>

<!-- Home.skyview -->
<skelpy setup screen>
</skelpy>

<template>
  <main><Badge label="new" /></main>
</template>
```

```skyview
<!-- ui/Badge.skyview -->
<skelpy setup>
  props(label: Text)
</skelpy>

<template>
  <span class="badge">{label}</span>
</template>

<!-- Home.skyview -->
<skelpy setup screen>
  import ui.Badge
</skelpy>

<template>
  <main><Badge label="new" /></main>
</template>
```

## screen-reader

What a screen reader says of a screen has to be there: an input bound by `s-model` has a label, a `<label>` around it or one that names its `id`, or an `aria-label`; a button has a text or an `aria-label`; and an `<img>` has an `alt`, which is `alt=""` for one that only decorates. The compiler reads the screen with its components in place, so a label around a component's input counts. Contrast and the rest of how a page looks are its stylesheet's, and are not checked.

```skyview wrong
<skelpy setup screen>
  local name = ""
</skelpy>

<template>
  <main>
    <input s-model="name" placeholder="Name" />
  </main>
</template>
```

```skyview
<skelpy setup screen>
  local name = ""
</skelpy>

<template>
  <main>
    <label>Name <input s-model="name" /></label>
  </main>
</template>
```

## keyboard

A person who does not use a mouse goes through a page with Tab and presses with Enter or Space. So a click is on an element Tab reaches and Enter presses: a `<button>`, an `<a>` with an `href`, an input, a `<select>`, a `<textarea>`, or a `<summary>`. A `<div>`, a `<li>`, or an `<a>` without `href` with `@click` is reached by a pointer only, and does not compile: a `<button type="button">` does what it did, and is styled as it was. A `tabindex` above 0 does not compile either: it changes the order Tab goes in, which is the order of the page; `tabindex="0"` puts an element in it where it stands.

```skyview wrong
<skelpy setup screen>
  local open = false
</skelpy>

<template>
  <main>
    <div class="card" @click="open = true">Details</div>
  </main>
</template>
```

```skyview
<skelpy setup screen>
  local open = false
</skelpy>

<template>
  <main>
    <button type="button" class="card" @click="open = true">Details</button>
  </main>
</template>
```

## flow-rows

A window holds the rows of a flow, and the server keeps them current, so the server finds the arguments a screen gives a flow itself, and what it keeps for a window has a bound. An argument is what the server has: a parameter of the screen, a `local`, a shared value, or a field of a row the flow is drawn inside, and not an `own` value, which stays on the device. A flow drawn inside others is drawn once for each value those rows give it, so they are the rows of a flow, whose `limit` is the bound, or a list the view writes, and not a list of a row, which may hold any number; and together they are at most 10,000 rows. The rows a value reads, `lines_of(order.id).length()`, are held to the same, and their arguments do not read a name that the value itself makes, as the row of a `map`: an `s-for` or an `s-if` around it makes one the server finds too. An `s-scroll` is around the rows of one `s-for`, inside the row whose rows it moves.

```skyview wrong
<!-- app.sky -->
record Line {
  id: Id
  of: Text
  tags: List[Text]
}

export view Shown(Line) {
  allow anyone
  id
  of
  tags
}

shared lines: List[Line] = []

export flow orders(lines) as Shown limit 50
export flow lines_of(lines, name: Text) as Shown limit 50 where of == name

<!-- Home.skyview -->
<skelpy setup screen>
  import app { orders, lines_of }
</skelpy>

<template>
  <ul>
    <li s-for="order in orders key order.id">
      <p s-for="tag in order.tags"><b s-for="line in lines_of(tag) key line.id">{line.of}</b></p>
    </li>
  </ul>
</template>
```

```skyview
<!-- app.sky -->
record Line {
  id: Id
  of: Text
  tags: List[Text]
}

export view Shown(Line) {
  allow anyone
  id
  of
  tags
}

shared lines: List[Line] = []

export flow orders(lines) as Shown limit 50
export flow lines_of(lines, name: Text) as Shown limit 50 where of == name

<!-- Home.skyview -->
<skelpy setup screen>
  import app { orders, lines_of }
</skelpy>

<template>
  <ul>
    <li s-for="order in orders key order.id">
      <b s-for="line in lines_of(order.of) key line.id">{line.of}</b>
    </li>
  </ul>
</template>
```

## view-texts

A view reads the texts of each language from the files `texts` names, each a map of keys to texts named by its language, `it.json`, `en.json`, as `t.key`, or `t.key(...)` with an argument for each hole in the order the first file writes them. Every key is in every file, and each key has the same holes in every language, so no window shows a key or an empty hole because its language was written later.

A text that counts is written for each form its language counts in, with the hole that is counted, `{ "by": "count", "one": "{count} table", "other": "{count} tables" }`: `one` and `other` in English and Italian, `one`, `few`, `many`, and `other` in Polish, `other` alone in Japanese, where a text may as well be written plain. A form that is missing, one the language has not, and a `by` that is given no number do not compile, and the mistake shows the forms.

```skyview wrong
<!-- i18n/en.json -->
{ "booked": "{count} tables booked" }

<!-- i18n/it.json -->
{ "booked": "tavoli prenotati" }

<!-- Home.skyview -->
<skelpy setup screen>
  texts "i18n/en.json", "i18n/it.json"
  local booked = 3
</skelpy>

<template>
  <main><p>{t.booked(booked)}</p></main>
</template>
```

```skyview
<!-- i18n/en.json -->
{ "booked": "{count} tables booked" }

<!-- i18n/it.json -->
{ "booked": "{count} tavoli prenotati" }

<!-- Home.skyview -->
<skelpy setup screen>
  texts "i18n/en.json", "i18n/it.json"
  local booked = 3
</skelpy>

<template>
  <main><p>{t.booked(booked)}</p></main>
</template>
```

## old-nodes

Before 3.9 a screen and a component were written with the nodes of Skelpy, `column`, `text`, `button`, in a `.sky` file. Now a screen or a component is a `.skyview` file, HTML with holes, and its module holds the data and the rules it reads: what a window shows is written as the web writes it, and the module does not change with it. `skelpy check --fix` moves every screen and component of a program to views, with what they looked like, and says what a view cannot say as the nodes did. A component of a package is a `.skyview` beside the package's `sky.json`.

```sky wrong
shared visits = 0

effect visit() {
  allow anyone
  visits <- visits + 1
}

screen Home {
  text "{visits} visits"
  button "Visit" -> visit()
}
```

```skyview
<!-- app.sky -->
export shared visits = 0

export effect visit() {
  allow anyone
  visits <- visits + 1
}

<!-- Home.skyview -->
<skelpy setup screen home>
  import app { visit, visits }
</skelpy>

<template>
  <main>
    <p>{visits} visits</p>
    <button type="button" @click="visit()">Visit</button>
  </main>
</template>
```

## tenant

A program that says `tenant Company members Member` keeps its organisations apart: each row of every other collection belongs to one company, by a field `company` that the compiler adds and fills, and an effect runs inside the company of its call, reads its rows only, and writes nothing that is the whole program's. An effect that says `outside tenant` runs in none, reads no company's rows, and may make a company with its first rows, each saying `company:` of the one it made; one that says `across tenants` reads and writes every company, and is the operator's, the clock's, or a gate's. A record of a company's rows made inside one says nothing of `company`, since the server fills it; one made across them says which. A screen of a company opens in the company the window is in; the home screen, and a screen that lists a person's companies, says `outside tenant`, and its `go` into a company names it: `go Projects() in m.company`. What would cross from one company to another does not compile, and the mistake says which place the program meant; the mended program says it.

```sky wrong
record Company {
  id: Id
  name: Text
}

record Member {
  id: Id
  person: Id
}

record Project {
  id: Id
  title: Text
}

shared companies: List[Company] = []
shared members: List[Member] = []
shared projects: List[Project] = []
shared opened = 0

tenant Company members Member

effect add_project(title: Text) -> Id {
  allow anyone
  let id = Id.new()
  projects[id] <- Project { id: id, title: title }
  opened <- opened + 1
  id
}
```

```sky
record Company {
  id: Id
  name: Text
  opened: Int
}

record Member {
  id: Id
  person: Id
}

record Project {
  id: Id
  title: Text
}

shared companies: List[Company] = []
shared members: List[Member] = []
shared projects: List[Project] = []

tenant Company members Member

effect add_project(title: Text) -> Id {
  allow anyone
  let id = Id.new()
  projects[id] <- Project { id: id, title: title }
  after 0.ms count_opened()
  id
}

effect count_opened() locks companies {
  allow caller == clock
  if companies[tenant] is some(found) {
    companies[tenant].opened <- found.opened + 1
  }
}
```

## purpose

A person's field may say what it is kept for, `personal note of owner: Text for support`, after a `purpose` that says it in a sentence, `purpose support "Answering a person's questions about their order"`. Then every effect, pure, view, and message that reads the field, writes it, or shows or sends it says `for` one of those purposes, after its parameters or its name. One that says no purpose, or another, does not compile: the field is used only for what it was given for, and the record of processing says so. A value takes its purposes along into a tuple, a map, an `Option`, and a `let`, and a model or a service that a condition on the value decides to ask is told it as well, whether the condition is around the call, also in a line of a value, or may have ended the effect before it, `allow`, `reject`, or `?`, so the call says one. Say the purpose where the use is what it is for; when it is not, the use is what to change. A purpose that no field is kept for does not compile either.

```sky wrong
purpose support "Answering a person's questions about their order"

record Ticket {
  id: Id
  owner: Id
  personal note of owner: Text for support
}

shared tickets: List[Ticket] = []

effect open(personal note of caller: Text) {
  allow anyone
  let id = Id.new()
  tickets[id] <- Ticket { id: id, owner: caller, note: note }
}
```

```sky
purpose support "Answering a person's questions about their order"

record Ticket {
  id: Id
  owner: Id
  personal note of owner: Text for support
}

shared tickets: List[Ticket] = []

effect open(personal note of caller: Text) for support {
  allow anyone
  let id = Id.new()
  tickets[id] <- Ticket { id: id, owner: caller, note: note }
}
```

A person's data goes to another system, a model, a service over HTTP, or a database a query asks, only by a call that says what for, after the call: `helper.ask(prompt) for support`. The purpose is one the effect says, and one of every field what is sent was made from, through every `let` and `pure`; a row sent whole is all of its person's fields. A call that sends nothing of a person's says no purpose.

```sky wrong
purpose support "Answering a person's questions about their order"

record Ticket {
  id: Id
  owner: Id
  personal note of owner: Text for support
}

shared tickets: List[Ticket] = []
secret helper = model("memory://helper") keeps nothing

effect open(personal note of caller: Text) for support {
  allow anyone
  let id = Id.new()
  tickets[id] <- Ticket { id: id, owner: caller, note: note }
}

effect suggest(helper: secret, personal question of caller: Text) -> Int for support {
  allow anyone
  let said = helper.ask("Answer briefly: {question}")
  0
}
```

```sky
purpose support "Answering a person's questions about their order"

record Ticket {
  id: Id
  owner: Id
  personal note of owner: Text for support
}

shared tickets: List[Ticket] = []
secret helper = model("memory://helper") keeps nothing

effect open(personal note of caller: Text) for support {
  allow anyone
  let id = Id.new()
  tickets[id] <- Ticket { id: id, owner: caller, note: note }
}

effect suggest(helper: secret, personal question of caller: Text) -> Int for support {
  allow anyone
  let said = helper.ask("Answer briefly: {question}") for support
  0
}
```

## kept-elsewhere

`forget` clears every copy of a person's data the program makes, and could not reach one another system keeps. So a model or a service is sent a person's data only when the program says what becomes of it there: `secret helper = model(...) keeps nothing`, when it keeps nothing of what it is sent, as a model under an agreement that it keeps no request; or, for a service that stores, `secret crm = http(...) forget "/people/{id}"`, the path where it deletes a person, which a forget asks and waits for. That is the program's word, which the record of processing states as such; when neither is true, send it nothing of a person's. A query of a database only reads what it is sent.

```sky wrong
purpose support "Answering a person's questions about their order"

record Ticket {
  id: Id
  owner: Id
  personal note of owner: Text for support
}

shared tickets: List[Ticket] = []
secret helper = model("memory://helper")

effect open(personal note of caller: Text) for support {
  allow anyone
  let id = Id.new()
  tickets[id] <- Ticket { id: id, owner: caller, note: note }
}

effect suggest(helper: secret, personal question of caller: Text) -> Int for support {
  allow anyone
  let said = helper.ask("Answer briefly: {question}") for support
  0
}
```

```sky
purpose support "Answering a person's questions about their order"

record Ticket {
  id: Id
  owner: Id
  personal note of owner: Text for support
}

shared tickets: List[Ticket] = []
secret helper = model("memory://helper") keeps nothing

effect open(personal note of caller: Text) for support {
  allow anyone
  let id = Id.new()
  tickets[id] <- Ticket { id: id, owner: caller, note: note }
}

effect suggest(helper: secret, personal question of caller: Text) -> Int for support {
  allow anyone
  let said = helper.ask("Answer briefly: {question}") for support
  0
}
```
