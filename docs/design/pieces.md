# A piece at a time

Status: designed, 31 December 2026, with the owner, who named the pieces and left their form to this design. Its steps are F2, F3, and the stages G and H of the [foundation roadmap](../foundation-roadmap.md#the-pieces). Nothing of it is built but [what each piece does alone today](#what-is-there-today); each step designs its part in full before it is built, and changes this page where it finds better.

Nobody rewrites a product that works for a new language, and nobody should have to. So a piece of Skelpy has to be worth taking by itself, into a stack that is not Skelpy's, by people who go on writing in their own language. Until now every piece supposed that Skelpy was on the other side: a screen spoke to a Skelpy server, a server kept its state in a Skelpy log, and what is outside reached in through a gate. That is the supposition this design drops. What a piece does for a Skelpy program it does for an application that is not one.

## The pieces

There are four, because four do a work of their own in a stack that exists:

- **Skelpy Back**, the server: the effects, who may call them, and data that stays live. In the place of Express, Phoenix, or axum, and of what is written around them.
- **Skelpy Store**, the log: every change an event, replayed, gone back to, and a person erased from every copy by a key. In the place of PostgreSQL, SQLite, or KurrentDB, as where an application keeps its data.
- **Skelpy Front**, the screens: a `.skyview`, checked against the kinds of what it shows, and live. In the place of React, Vue, or Svelte.
- **Skelpy Native**, the clients: an application on a phone, a computer, a terminal, or a device, with what it keeps while offline. In the place of the layer of data that each application writes by hand.

**Skelpy One** is the four together: a program with its screens, its server, and its log in one file, as Skelpy has been until now.

The language is not a piece. An application in TypeScript with pages in Vue and its data in MySQL has no use for a language alone; it is what the four are written in, and what makes them one thing. The checks of a person's data and the tools for agents are not pieces either: they are not a part of a product but beside it, and they come with each piece.

## A piece stands alone

A piece works alone, with any of the others, and with all of them, and what it is worth does not come from another piece. Skelpy Front is as light and as quick in a page that any server serves as in one a Skelpy server serves; Skelpy Back answers a page of React as it answers a Skelpy screen; Skelpy Store is as fast under an application as under a Skelpy program. Another piece may add to one, as a Skelpy server that draws the first screen of a page before the browser asks for anything, and is never what makes it good: who takes one piece has that one. The owner asked for it on 1 January 2027, for the speed of a piece by name: a piece that is fast because of another is slow where the other is not.

So a measure of a piece says what was there, the piece alone or with which others, and a design that makes one piece better through another is an addition to a design that makes it good alone, never in its place. Where a piece leans on another today, [what is there today](#what-is-there-today) says so, with the step that ends it.

## What a piece is held to

Each piece is meant to be the best of what it is taken in place of, in what is measured first and in the details: the fastest, the lightest, the least to write, the easiest to take. As good as the others is not where the work stops; where nothing is given up for it, a piece is worked on until it is ahead.

Behind in a measure is one of two things. It is a price, when it is paid to be ahead in several other measures: the cost and what it buys are then measured, and the reason is written beside the measure. The window is compiled to be small and not to be fast, a seventh more of script for a change, which no one sees, for a fifth less to download, which a first visit on a phone sees as half a second (`crates/skelpy-server/build.rs`). Or it is a defect, when nothing is gained for it, or what is gained cannot be measured: it is then fixed, or written in [the limits](../limits.md) with its cause and the step that ends it. The owner asked for it on 31 December 2026.

## One file says it

Who takes a piece says the data and the rules once, in a Skelpy file, and writes nothing else in Skelpy. The file of a shop of lamps:

```sky
record Lamp {
  id: Id
  name: Text
  stock: Int
}

enum Refused { Unknown, OnlyLeft(Int) }

shared lamps: List[Lamp] = []

effect add_lamp(name: Text, stock: Int) -> Id {
  allow caller == operator
  let id = Id.new()
  lamps[id] <- Lamp { id: id, name: name, stock: stock }
  id
}

effect sell(lamp: Id, count: Int) -> Result[Int, Refused] {
  allow anyone
  let held = lamps[lamp].or_err(Unknown)?
  if held.stock < count {
    return err(OnlyLeft(held.stock))
  }
  lamps[lamp] <- Lamp { ..held, stock: held.stock - count }
  ok(held.stock - count)
}

view Shelf(Lamp) {
  allow anyone
  id
  name
  stock
}

flow shelf(lamps) as Shelf sort name
flow low(lamps) as Shelf where stock < 5 sort stock
```

It is a program as any other, so everything that holds of a program holds of it: it is checked, its tests run with `--simulate`, `skelpy map` says who may call what, and the log replays. From it `skelpy client typescript` writes what TypeScript calls it by. The contract is made from the program, never written a second time ([rule 20](../design-limits.md)).

## The form of the code

Each choice below was made by writing the alternatives as a programmer in TypeScript would use them. The one kept is the one that reads best and costs nothing when it runs.

```ts
import { connect } from "./lamps"

const shop = await connect("https://lamps.example.com")

const desk = await shop.add_lamp("Desk lamp", 5)

const sold = await shop.sell(desk, 2)
if ("err" in sold) console.log("not sold:", sold.err)
else console.log(sold.ok, "left")

const shelf = await shop.shelf()
shop.low().subscribe((lamps) => console.log(lamps.length, "run low"))
```

**One file is written, beside the code that uses it.** `skelpy client typescript lamps.sky` writes `lamps.ts`: the kinds, and a `connect` that knows them. The other ways are to write into `node_modules`, which an editor and a bundler then have to be told about, or to write a folder of many files, which is more to read for the same lines. A file is read, compared in a review, and kept in the repository or not, as its team likes.

**A name is the one the program gives.** `add_lamp` is `add_lamp` in TypeScript, and a field `stock` is `stock`. Giving each name the form that TypeScript likes, `addLamp`, would make two names of one thing, which a search for either does not find, and would have every row of every flow written again on its way with other names. A team that wants `addLamp` writes `addLamp` in its Skelpy file: the names are theirs.

**A call reads as the program writes it.** `shop.sell(desk, 2)` is `sell(desk, 2)` of a test of the program. The other way, one object of named arguments, `shop.sell({ lamp: desk, count: 2 })`, is more to write at each call and makes an object for each; an editor shows the names of the arguments as they are typed either way. Over HTTP, with no client, the arguments are named, since who writes them has no editor that knows the program.

**What the program answers is a value, and what stopped the call is thrown.** `sell` answers a `Result`, and TypeScript is given it as the JSON it [already has](../reference.md#json), `{ ok: 3 }` or `{ err: { OnlyLeft: 1 } }`, with a kind that says both: a programmer cannot forget the refusal, as the compiler of a `match` does not let them. What is not the program's answer, a caller the `allow` refuses, a server that is not reached, a call that waited too long, is thrown, as a function of TypeScript that could not do its work throws.

**A flow is one thing that is read once or watched.** `await shop.shelf()` is its rows now. `shop.shelf().subscribe(...)` is told them now and at each change. The same `shop.shelf()` is what a framework watches, with nothing more to learn than what that framework already has:

```tsx
// React
const lamps = useLive(shop.shelf())
```

```ts
// Vue
const lamps = useLive(shop.shelf())
```

```svelte
<!-- Svelte: what a flow gives is a store already -->
{#each $shelf as lamp (lamp.id)} ... {/each}
```

The other ways are a hook written for each flow, `useShelf()`, which is three writers of code, one for each framework, where one will do; and a query that is described and then run, `useQuery(api.shelf, {})`, which is two things to hold for one. What a flow gives has `get` and `subscribe` and nothing else: it is what React's `useSyncExternalStore` takes, what a store of Svelte is, and what a ref of Vue is made from in three lines. In Swift it is an `AsyncSequence`, and in Kotlin a `Flow`.

Asked twice with the same arguments, a flow is the same thing, so it is asked where it is used. A change gives rows that share each row that did not change, so a list that compares its rows draws again only those that did.

**A kind is the kind of its JSON.** Each kind has [one form in JSON](../reference.md#json) already, and TypeScript is given that form with its kind, so nothing is converted on the way: a row costs what reading it costs.

| In Skelpy | In TypeScript |
| --- | --- |
| `Text`, `Bool`, `Float` | `string`, `boolean`, `number` |
| `Int`, and a kind of 32 bits or fewer | `number` |
| `u64`, `i128`, `u128` | `bigint` |
| `Decimal`, `Money[eur]` | The text of its digits; `{ amount, currency: "EUR" }` |
| `Id`, `Time`, `Date`, `Duration`, `Bytes` | A text of a kind of its own, so an `Id` is not given where a `Time` is asked |
| `List[T]`, `Set[T]`, a tuple | `readonly T[]`, a tuple |
| `Map[K, V]` | An object, by its keys |
| A record | An `interface` of its fields, read only |
| An enum | `"Wall" \| { Door: string }`: a tag alone, or with what it holds |
| `Option[T]`, `Result[T, E]` | `T \| null`; `{ ok: T } \| { err: E }` |

An `Int` is a `number` because a count, a size, and a place are what an `Int` almost always is, and `lamp.stock + 1` has to be what it reads as. The other ways, a `bigint` or `number | string` for each `Int`, would make every sum of an application pay for the few numbers past 2^53, which a number of JavaScript does not hold. Such a number is never given as a number that is another: the read fails, and says the field and that its kind is to be one of more bits, which TypeScript is given as a `bigint`.

**Who calls is said where the connection is made.** A page gives the token its people already have (F3), as a function, so one that is renewed is read again: `connect(url, { token: () => session.token })`. A server gives its key (F2), and says for whom it calls where it calls: `shop.for(order.buyer).sell(desk, 1)`.

## Skelpy Back: any page, any language

A page in React, Vue, or Svelte takes Skelpy Back with the lines above. What is not TypeScript, or wants no client, speaks HTTP, since the socket of a window is not what a script, a job, or a service of another language holds open (G1):

```
POST /call/sell          {"lamp": "5f0c...", "count": 2}        idempotency-key: 7f3c...
  200  {"ok": 3}
  200  {"err": {"OnlyLeft": 1}}
  403  when its allow refuses the caller

GET  /flow/low                                    its rows now
GET  /flow/low   accept: text/event-stream        its rows, and each change after
```

It is the door a gate already is, `POST /gates/<gate>` with its key, opened to every caller that proves who it is, and to what a flow gives. Nothing is added to the rules: a request is a call as any other, behind the same `allow` and through the same view. A second set of rules for requests would be a second place to get them wrong.

The description of these requests, as OpenAPI, is made from the program, so the tools a language already has for it write its client.

## Skelpy Store: inside an application, or beside it

An application's server takes Skelpy Store in the place of its database, or beside it. The same file is written, and the same lines call it; only where the store is differs:

```ts
import { open } from "./lamps"

const store = await open("./data")      // inside this process: no server to run

app.post("/lamps", async (req, res) => res.json(await store.add_lamp(req.body.name, req.body.stock)))
app.get("/lamps", async (_req, res) => res.json(await store.shelf()))
```

`open` loads the runtime as a library (H2) and keeps the log in a folder, as SQLite keeps a file. `connect` reaches a store that runs beside the application, as PostgreSQL does, when more than one process writes. The pages of the application go on speaking to its server, in whatever they are written in.

The application that opens a store is its operator. It knows who its people are, and says for whom it calls, `store.for(person).write(note)`, so what is a person's is theirs in the log, and `store.forget(person)` erases it from every copy.

The other way was a store with an interface of its own, `store.append(stream, event)`, as an event store has. It would be a second product, with none of what a program gives: the rules of the data would be back in the application, written by hand, and no compiler would hold them.

## Skelpy Front: a screen in any page

A screen is built as a custom element, the one form that React, Vue, Svelte, and a page of plain HTML all take:

```html
<script type="module" src="/lamps/shelf.js"></script>

<lamps-shelf server="https://lamps.example.com"></lamps-shelf>
```

With `server`, it is a window of a Skelpy server. Without, the page gives it what it shows and is asked what it calls, with the kinds `skelpy client` wrote:

```ts
const shelf = document.querySelector("lamps-shelf")!
shelf.given = {
  shelf: live(rows),                              // what the page fetched, and sets again when it changes
  sell: (lamp, count) => api.sell(lamp, count),   // the application's own server
}
```

The contract of such a screen is a Skelpy file that says the kinds and holds no body, since the bodies are the application's:

```sky fragment
given shelf: List[Lamp]
given effect sell(lamp: Id, count: Int) -> Result[Int, Refused]
```

The template is checked against it as any template is. The other way was to write a component for each framework, three builds of each screen to keep alike; an element is one, and each framework already knows how to hold it.

## Skelpy Native

An application on a phone takes the client library (G2) as a package of Swift or of Kotlin, and `skelpy client swift` writes its kinds, by the same rules: an effect is a function that is awaited, and a flow is what the language reads a thing that changes by. What the application keeps while offline, and the calls it made meanwhile, are the library's (G4), not written again in each application.

## What makes a piece safe to take

- **The sign-in that is there** (F3). Nobody signs in twice: a token of the application's own provider says who calls.
- **Data that comes in, and goes out** (H3). The rows an application has are brought in, or followed where they are; and what is in a store is written out as rows. A piece that cannot be left is not taken.
- **Changes that are said** (G1, G3). A program that changes says which of its changes break a client made before, when the client is built and when it connects, and not when a person meets it.
- **An example that is not Skelpy's**, for each piece, built and run by CI: the proof that it works is a stack people have, not a page that says so.
- **A measure beside what it replaces** (E4, E5), with the numbers Skelpy loses too.

## One repository, one version

The pieces share the bytes of a value, the protocols, and the log. Kept in one repository and released under one version, a client and a server of the same number always fit, one conformance suite holds them all, and who takes a piece reads one number. Several repositories would give each piece a version of its own, and a table of which fits which, to be got wrong.

Each piece is installed alone, in the form its stack installs (H4): the server and the store as one file and as an image for containers; the command as a package of npm too; the clients and the screens as packages of npm, and for a phone a package of Swift and one of Kotlin; the library as a crate, a header for C, and a package of Node. A registry that takes a package only from the root of a repository of its own, as the package manager of Swift does, is given a copy that the release writes, and nothing is edited there. The names on each registry are taken by the first release that publishes them.

## What is there today

- **Skelpy Back** reads and writes PostgreSQL, MySQL, and SQLite, is called by another system through a gate, signed and once for each key, and calls one as a service. A page reaches it only as a Skelpy screen, until a server is reached over HTTP (G1).
- **Skelpy Store** is there only under a program that is its own server, until the runtime is loaded as a library (H2). It is measured alone, as a library, beside PostgreSQL, SQLite, and KurrentDB in [the comparison](../compare.md#the-stores-side-by-side).
- **Skelpy Front** runs on a Skelpy server, which sends it its screens and what changes in them, until a screen is an element of any page (H1), and takes a component written in JavaScript as a widget. Its measures beside React, Vue, and Svelte are [of the two together](../compare.md#the-screens-side-by-side).
- **Skelpy Native** is not there: the client library runs in a browser (G2, G4).
