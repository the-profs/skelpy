# Design: screens and components written as markup

Status: built, released in 0.4.0, as [roadmap](../roadmap.md) 3.9 says: views are read, checked, drawn, import their files, icons, and texts, work out what a screen receives from its template, and read the states of a window; the old nodes are gone, and `check --fix` moves a screen of them to its view. The surface of a screen, why a value is what it is, the cause of a patch, and `derived` are built too, as roadmap 4.3 says.

## The problem

A screen today draws itself with Skelpy's own nodes and looks: `column gap 12`, `row`, `layer`, `text "..." ink "#6B5D52" size 14`, `button ... paper "#241C15" radius 12`. The runtime builds the page from them, and `app.css` can only be laid over a page whose structure Skelpy chose. A frontend that works with Tailwind, its own CSS, or a design system cannot use what it already knows, and Skelpy keeps a second, smaller styling language that nobody asked for.

What Skelpy is good at is everything except the look: which values a window may see, what may change them, what crosses the wire, and keeping every window current. So it keeps those, and the look goes to the frontend.

## The split

It looks like a model, a controller, and a view, as a PHP framework has them, but no one writes the layer between that a framework needs, the view-model of MVVM or the API of a backend. That layer is where a frontend decides what to load, how to keep it current, what to send back, and how to show it loading, refused, or old, and where data goes where it should not. Skelpy knows all of it already, from the program, so the compiler works it out.

| Part | In Skelpy | What it owns |
| --- | --- | --- |
| Model | `record`, `shared`, `view`, `flow`, `replica` | The data, and what of it may leave the server |
| Controller | `effect`, with `allow` and `reject` | The only ways the data changes |
| Contract | Worked out by the compiler, never written | What one window receives, holds, and may call: the names its template reads, through the views whose `allow` lets them through, and the effects it calls |
| View | `<skelpy setup>` and `<template>`, in the file of a screen or a component | Its address, its own state, and its markup, in HTML, with any CSS |

The server enforces the contract whatever the view asks for. A template that reads `b.name` where the view does not list `name` does not compile; and if it did, the server would not send it. Nor does one that gives `b` to a pure that reads `name`, as deep as that is: a row of a view is a kind of its own, the record with the fields that the view shows, and a pure is read again with it. The names of fields were compared before, and what a page shows blank was found by looking at it: a pure that read a field that was not sent compiled, as did a page that read one a second view of the screen happened to show. The contract is not written, and it is not hidden either: `skelpy surface` prints it (see [the surface of a screen](#the-surface-of-a-screen)).

## A component is a file

A component is one file, as in Vue: the Skelpy of it in `<skelpy setup>`, and its markup in `<template>`. Its extension is `.skyview`, and its name is the component's name, `BookingCard.skyview` for `BookingCard`. A `.sky` file is a module, as today, and holds the model and the controller; a `.skyview` file holds a screen or a component, and nothing else. So the two grammars, Skelpy alone and HTML around a block of Skelpy, are told apart by the name of the file, which an editor, Tailwind, and the compiler all read.

```html
<skelpy setup>
  import bookings

  props(seats: Int, note: Option[Text], on_cancel: Action)
  own open = false
</skelpy>

<template>
  <article class="rounded-xl border p-4">
    <header class="flex justify-between">
      <h3>{seats} seats</h3>
      <button @click="open = not open" :aria-expanded="open">Details</button>
    </header>
    <p s-if="open and note is some(n)" class="italic">{n}</p>
    <slot />
    <footer>
      <slot name="actions" />
      <button @click="on_cancel">Cancel</button>
    </footer>
  </article>
</template>
```

`<skelpy setup>` holds what the template reads besides its markup: `import`s, `props(...)`, `own` values, and `pure`s of its own, which only it calls. An `effect`, a `shared`, a `record`, a `view`, or a `flow` there does not compile: they belong to a `.sky` module, where the rules of the data are kept apart from how one piece of the page looks; and a `<template>` in a `.sky` file does not compile either.

`props(...)` are the component's parameters, each of a kind, as a component's parameters are today. A prop of kind `Action` is an event the user of the component gives. A component reads its props, its `own` values, and its pures, and nothing else: no `shared`, no flow, no collection. What it shows is what it was given.

`<template>` holds one element, the root, so the attributes the component is given have one place to go. A file has one `<skelpy setup>` and one `<template>`, in that order or the other, and nothing else outside them but blank lines and comments, `<!-- ... -->`.

## Using a component

From a screen's template, or another component's:

```html
<BookingCard :seats="b.seats" :note="b.note" @cancel="forget_me()" class="bg-sky-200" />

<BookingCard :seats="b.seats" :note="b.note" @cancel="forget_me()" class="bg-sky-200">
  <span class="text-sm">booked tonight</span>
  <template #actions>
    <a :href="'/Seats/' + b.id">Seats</a>
  </template>
</BookingCard>
```

- `:seats="..."` is a Skelpy expression, checked against the prop's kind. A prop the component does not have, a prop of the wrong kind, and a missing prop do not compile.
- `@cancel="..."` gives the prop `on_cancel` an action: an effect called, `go` to a screen, or an assignment of a `local` or `own`.
- `class`, `id`, `aria-*`, `data-*`, `title`, and `style` that the component does not take as props fall through to its root. `class` and `style` are added to the root's own; any other attribute replaces the root's.
- What is written between the tags goes to `<slot />`. `<template #actions>` fills `<slot name="actions" />`. A slot that is not filled shows what the component wrote inside it, or nothing.

A tag that starts with a capital letter is a component, found as any name is, in the module or through `import`; a tag in lower case is an HTML element. A component of a package is used the same way, `use shop.PriceTag`, and brings no CSS of its own but its package's one stylesheet.

## `own`: a component's own value

`own open = false` is a value that belongs to one instance of the component, on the device: a menu open or closed, a tab chosen, a text being typed before it is sent. It is Vue's `ref`, named for what it is: the component's own.

- It is declared in `<skelpy setup>`. Only the instance reads and writes it, by `=` in an action, and the template reads it as any name.
- The server never receives it, and no effect, flow, or other component reads it. It is not a `local`, which belongs to the window and which the server knows.
- It starts at its value each time the instance appears: when its `s-if` becomes true, or when its row comes into a `s-for`, by the row's key. A row that stays keeps its `own` values while the rows around it change.
- It holds any value a template can hold, a person's value included, which then stays on that device as the template shows it.

A screen has `local` and `presence`, as today, and may have `own` values too, for what is only the page's own.

## A screen is a file

A screen is a file of the same shape, whose setup says `screen`:

```html
<skelpy setup screen>
  import bookings

  allow anyone
  local name = ""
  local seats = "2"
  local note = ""
</skelpy>

<template>
  <main class="mx-auto max-w-xl space-y-4 p-6">
    <h1 class="text-2xl font-bold">{tonight.count()} tables booked</h1>
    <form s-form class="grid gap-2">
      <label>Your name <input s-model="name" /></label>
      <label>Seats <input s-model="seats" inputmode="numeric" /></label>
      <button s-if="Int.parse(seats) is some(n)" @click="book(name, n, note)">Book</button>
    </form>
    <ul s-scroll="tonight" class="divide-y">
      <li s-for="b in tonight key b.id">
        <BookingCard :seats="b.seats" :note="b.note" @cancel="forget_me()" />
      </li>
    </ul>
  </main>
</template>
```

The setup of a screen is what the head of a screen is today but `sees`: `params(...)`, which make its address, `allow`, `local`, `presence`, and `own` values and pures as a component has them. What it reads of the server is worked out from its template: the flows it walks, totals, and lookups name their views, and a view's `allow` is what lets a row through, so `sees` would only say again what the template says. A screen of a `.sky` module still writes `sees` until the old nodes go. `Home.skyview` is the screen `Home`, at `/Home/...`, and the first screen of the program, as today, is the one at `/`.

A program is then a folder of modules, which hold the data and the effects, and of screens and components, which hold the pages: `bookings.sky`, `Home.skyview`, `BookingCard.skyview`.

## The states of a window

What a view-model handles by hand elsewhere, a frontend's loading, error, and stale states, are names every template reads, and nothing else is needed to show them:

| Written | What it is |
| --- | --- |
| `pending book` | A `Bool`: a call of the effect `book` from this window is on its way, or its message has not committed |
| `refusal book` | Why this window's last call of `book` was refused, which a new call clears: an `Option[Text]`, or, of an effect that gives a `Result[T, Reason]`, an `Option[Reason]`, its `err` ([results](results.md#what-a-page-is-told)) |
| `pending book(seat.id)`, `refusal book(seat.id)` | The same of the calls that were given `seat.id` first, one argument or more in their order: the button of a row, and what is said beside it |
| `forgotten caller` | A `Bool`: the person at the window has been forgotten |
| `offline` | A `Bool`: the window has lost the server, and what it shows is the last it was sent |

So `<button :disabled="pending book">`, `<p s-if="refusal book is some(why)" role="alert">{why}</p>`, and `<div s-if="offline" class="banner">` are a view's whole handling of them. They are the window's own, and no effect reads them.

A list with a button in each row has one effect and many places to say why it was refused. `refusal book` is of the last call of any row, so each would say it, and to put the row's `Id` in each reason only for the page to tell them apart would shape what an effect says by where it is shown. What a call was given says which row it was of, and the window knows it: a call of another row leaves what is said of this one, and a new call of this one clears it.

A button whose call is refused and does nothing that a person can see is the worst answer a page gives, and the easiest to write: nothing is missing from the view until someone is refused. So a refusal that the page on the screen does not read is said by the window, at the foot of the page, as an alert a screen reader reads; one it reads is said there alone. The words a call fails with, `busy` or `forbidden`, are for a test and a log: a person is told a sentence, in the language of the page, which the client has for seven languages. What a program refuses with is its own text, in its own words, or a value the page has words for in each language.

## The surface of a screen

The contract of a screen is computed, and printed so a person, an auditor, or an agent can read it ([roadmap](../roadmap.md) 4.3). `skelpy surface Home` lists each name the screen reads and where it lives: on the server only, in the window (`local`), on the device only (`own`), kept current (a flow), personal and whose, a copy that may be old, a text of a language; and each effect it may call, with what that effect changes. `skelpy why Home b.name` says through which view, `allow`, and flow a value reaches the screen. Under `skelpy dev` a patch carries its cause, the effect, its caller, and what changed, so the page can say why it changed.

A value worked out from others and named in the setup, `derived total = lines.sum(|l| l.price)`, is read only, worked out on the device, or on the server for a total of a flow, and keeps the marks of what it reads, personal or a copy: each read of its name is its expression. The window works it out once for every place that reads it, and again when something it read is another, as it does what a component is given for a prop: each such expression has a number, and the window keeps its value with the names it read and what each was. It is Vue's `computed`, and the last thing a view-model held.

## What a view imports

A `.skyview` imports three kinds of file in its setup, each by its path from the program's folder, with `.` for `/` as a module's name is written:

```html
<skelpy setup screen>
  import bookings                       // a module: bookings.sky, its exports as bookings.name
  import bookings { Table, tonight }    // or some of them by name
  import ui.BookingCard                 // a component: ui/BookingCard.skyview, used as <BookingCard>
  import ui.BookingCard as Card         // used as <Card>
  use shop.PriceTag                     // a component a package gives, its PriceTag.skyview
  style "home.css"                      // a stylesheet of the program
</skelpy>
```

- A module is imported as today, and its views, flows, effects, pures, records, and screens are reached by its name.
- A component is imported by its file, and the name of the file is the tag: the last part, `BookingCard`, or the name `as` gives. A tag that names no component imported, and none of the same file's folder, does not compile, with the nearest name offered. Components of one folder see each other without an import, as the files of one feature are written together.
- A stylesheet is `style "path.css"`: a file of the program; the stylesheet of a package is served to a program that uses the package. It is served from the program's address with the same rules as `app.css`, once however many views import it, in the order the views were first imported, after `app.css`. A path outside the program, an address on the network, and a file that is not there do not compile. A stylesheet is not read by the compiler; `@import` inside it reaches only what the browser allows the page, which is the program's own files.
- A `.sky` module never imports a `.skyview`: the data does not depend on how it is shown. A view imports views and modules. Two views may import each other, as a screen and the one it goes back to do, since a view is found by its name and not read in an order; a component that holds itself, directly or through others, does not compile.
- A package gives components as `.skyview` files beside its `sky.json`, and they are checked against its hash as its modules are. A component of a package is named by the package, `shop.PriceTag`, so it does not meet a view of the program; its look is the package's one stylesheet, so it imports no file of its own, and a package has no screen.

A view imports the files a page is made of too: pictures, icons, fonts, and the texts of each language.

```html
<skelpy setup>
  asset logo = "img/logo.svg"           // a file the page shows or links: logo is its address
  import icons.Trash                    // icons/Trash.svg, used as <Trash class="h-4 w-4" />
  font "fonts/Inter.woff2"              // a font the page loads first
  texts "i18n/it.json", "i18n/en.json"  // the texts of each language, read as t.key(...)
</skelpy>

<template>
  <header>
    <img :src="logo" alt="Bistro" />
    <h1>{t.tables_booked(booked)}</h1>
    <button @click="forget_me()" :aria-label="t.forget_me"><Trash class="h-4 w-4" /></button>
  </header>
</template>
```

- **A file**, `asset name = "path"`: a picture, a PDF, or any file a page shows or links, of the program. `name` is a `Text`, its address, with a hash of its bytes in it, `/assets/logo.3f2a9c.svg`, so a browser keeps it as long as the file does not change. A file that is not there does not compile, and `skelpy build` carries every file a view names into the server, as it carries `app.css`.
- **An icon**, `import icons.Trash`: an `.svg` file is a component with no props, whose root is its `<svg>`. The attributes it is given fall through to it, so `class` colours it with `currentColor` and sizes it. A set of icons a package gives is not built yet. An `.svg` with a `<script>` or an attribute `on...` does not compile.
- **A font**, `font "path.woff2"`: served as a file, and named in the head of every page that shows the view, so the browser loads it before the text and the text does not change its face while the page opens. The stylesheet says which elements use it, with `@font-face` naming the same file.
- **The texts of each language**, `texts "i18n/it.json", "i18n/en.json"`: each file a map of keys to texts, with holes, `"tables_booked": "{count} tables booked"`. The view reads them as `t.tables_booked(booked)`, or `t.forget_me` for a text without holes. A key that is not in every file, a hole that is not in every language, and a value of a kind a hole cannot show do not compile. The window's language is the browser's, among those the files give, and a screen may set it by a `local` named `language`, which says the one in use where it starts as an empty text; the server sends a window the texts of its language only.

A view does not import data, which is a model's, in a `shared` or an `enum` of a `.sky` module; nor markup to put into the page from a file, which is how a page is made to run what it should not. A component that renders a text as markup it builds itself, as Markdown, is a component like any other.

## The template language

It is HTML, with holes, a few attributes that Skelpy reads, and nothing that runs code of its own.

| Written | What it does |
| --- | --- |
| `{expr}` | A hole in a text or an attribute's value. The value is put as text, never as markup |
| `:attr="expr"` | The attribute's value is the expression: a `Text`, a number, or a `Bool`, which sets or removes it. `:class` and `:style` add to the static ones |
| `@click`, `@submit`, `@input`, `@change`, `@enter` | An action when that happens: an effect called, `go`, `back`, or `=` on a `local` or `own` |
| `s-if`, `s-else-if`, `s-else` | The element is there only when its condition holds |
| `s-for="b in tonight key b.id"` | One element for each row of a flow, also of one given arguments, which may read a row it is drawn inside, or for each item of a list the window has: a field of a row, `b.tags`, a `local`, or what a map or a set gives, `prices.entries()`. A flow's rows need a key |
| `s-model="name"`, `s-model="draft.item"` | An input, a textarea, or a select bound to a `local` or `own`, or to a field of the record one holds. A number, an amount, a `Date`, or a `Duration` is read with the check of its kind, on the device and on the server; a checkbox holds a `Bool`, and a radio or a select one of the values it is given, a tag of an enum or the `Id` of a row among them; empty is `none` for an `Option` |
| `<title>` | The name of the page, wherever in the template it stands; without one, the text of the first `<h1>` |
| `s-live="300.ms"` | An input's `@input` waits until typing stops that long |
| `s-scroll="tonight"` | The element is the window of that flow: the wheel, a drag, and the keyboard move it, and the server sends the rows of the window |
| `s-form` | The inputs inside it are cleared when a call of its buttons commits, and Enter presses its first button that calls |
| `<slot />`, `<slot name="..." />` | Where a component puts what it was given |

What does not compile:

- `<script>`, an attribute `on...`, `v-html` or anything like it, and a `:href` or `:src` whose scheme is not `http`, `https`, `mailto`, or a path. A template cannot run JavaScript or put markup from a value into the page.
- A hole that is not a Skelpy expression, a name that is not there, a field the screen's views do not list, and an action of the wrong kind, each as a screen's nodes are checked today.
- An element that is not closed, a closing tag that does not match, and a component with more than one root.
- For a person using a screen reader: an input with `s-model` and no label (a `<label>` around it or naming its `id`, or `aria-label`), a button with no text and no `aria-label`, and an `<img>` with no `alt`. - For a person using the keyboard: a `@click` on an element Tab does not reach or Enter does not press, and a `tabindex` above 0.

These are what of roadmap 4.6 the compiler can see. Contrast is the stylesheet's, as the browser applies it, so the window checks it under `skelpy dev`, with whether a focus the keyboard gives shows; and a window that comes to another screen puts the focus on its heading (reference, Views).

## JavaScript of its own

A chart, a map, or an editor needs code that Skelpy does not write ([roadmap](../roadmap.md) 3.10, built). It is a widget, `import widget Chart from "widgets/chart.js" { points: List[Point]  on pick(day: Int) }`, used as a tag: it is given only its props, which came through the views as any value does, and it answers only by the events its import declares, each with the kinds of its values, whose actions run as a button's do. Fenced means fenced in the browser too, and not only in the compiler: the widget runs in an `<iframe sandbox="allow-scripts">`, whose origin is no one's, so it reads nothing of the page, its cookies, or its storage, under a policy that lets it load nothing and reach no address, so it talks to no server, and it is given its props by a message and gives its events by one, which the page checks before it acts. The map says which screens run code that is not Skelpy's, and by which file.

What was weighed: a widget in the page itself, as a Vue component is, could read every value of the window and send it anywhere, which is what the views are there to stop; a Web Worker has no page to draw on; a frame with the page's origin would read the page. Its events take a number, a `Text`, a `Bool`, or an `Id`, which a window sends anyway; a record from a widget is not taken, since nothing but its kinds would check it.

## CSS and Tailwind

The program's styles are its own. `app.css` beside the program is served as today, and a view brings its own with `style`. Tailwind finds its classes in the views as in any file: `content: ["./**/*.skyview"]`, and its output is `app.css`. A class that is built from an expression, `:class="late ? 'text-red-600' : ''"`, is written whole, as Tailwind asks of any template.

## What goes away

Gone, since 3.9: the nodes `column`, `row`, `scroll`, `table`, `cell`, `layer`, `form`, `text`, `button`, and `input`, and the looks `gap`, `ink`, `paper`, `pad`, `radius`, `size`, `cap`, `grow`, and `face`, with the styles of packages that give a `face`. What they did that was not a look is kept as an attribute: a window of a flow is `s-scroll`, a form that clears is `s-form`, a dialog is an element the template shows with `s-if`.

A screen or a component written with them does not compile, and says so (`skelpy explain old-nodes`). `skelpy check --fix` writes each into a `.skyview` of its own, named with a capital letter for each word, a setup and a template: each node as an element with a class of its own name, `<div class="sky-column">`, and a stylesheet `skelpy.css` that gives those classes what the nodes looked like, so a program that is moved looks as it did and can then be styled as its authors want.

## What stays Skelpy's

Everything that is a value, a rule, or a wire: what a window is sent and when, a flow's window as it moves, a form's inputs cleared on commit, the checks of an input, the screen's address and `go` and `back`, a preview computed on the device, the size of each patch that `--slow` shows. The runtime builds the page from the template, keeps it current with the same patches as today, and touches only the elements and attributes that hold a hole.

## What a paint draws

A window holds the page as it drew it, and a paint tells the page what differs. What a paint works out is, in turn, what may differ: it draws again the parts that read what changed, each where it stands, so a change costs what it changes and not what the screen holds, and a paint when nothing changed costs nothing.

A part is an element, or a row of an `s-for`; what is outside every element is the screen's own part. As a part is drawn it says what it reads of the window: a `local`, an `own` value, a name the server sent, whether a call it asks about is on its way, why one was refused, whether the server is there, whether its caller was forgotten. What a part reads is its own, and not of the parts it is drawn in. The window keeps each thing read once, with the parts that read it (`crates/skelpy-client/src/watch.rs`). A paint looks at each thing once, and draws again the parts that read one that is no more what it was, with two more:

- a control a person changed since the template last said what it holds. A box that a person ticks, whose call is then refused, is told again what it holds;
- a part that said a mistake, which is said at every paint. A mistake is of the part that said it, and not of the parts that one is in.

An element is drawn again where it stands: from the node it was drawn from, inside the names it was drawn inside, with nothing around it or beside it drawn. A row is drawn by the element its `s-for` is in, which finds each row among the others, so that element is drawn again, and its other rows stand. A part is drawn after the parts it is in, whatever order they are found in, since drawing one may let go of a part in it, or give it another row to be drawn from; and a paint draws a part once.

An `s-for` does not go through its rows to find the ones a patch wrote. Its list is then the one its rows were drawn from, with some rows written again where they were, and the two share all the rest: the rows written are found through what they do not share (`List::rewritten_from` in `skelpy-core`), and each is drawn in its place, with no other row looked at. A row that changed costs the same in a list of ten rows and in one of ten thousand. A list a row came to or went from says so before a row is read, and its rows are gone through, each found among the others, as are those of an `s-for` one of whose rows is to be drawn again for what it read, and of one whose row has another key than the row drawn at its place.

Where a part is drawn again, what is drawn in it stands when all of these hold:

- An element is drawn from the node it was drawn from, inside the same names.
- A row is the same row: the very value the window held at the paint before. A patch that changes one row of a flow leaves the others as they were, also when rows come or go between them (`value/delta.rs` in `skelpy-core`).
- The `s-for` of a row is the one it was drawn from, inside the same names. The rows of an `s-for` inside a row are drawn again when the row around them is another, since what their events do reads it.
- The row is not itself to be drawn again, for what it read where its key is worked out.

A control bound to a value is told what it holds when that is not what it was last told, or was given by a person, and not at every paint: the page gives the window all that a person does to a control, so the window knows what each one holds. A `<select>` holds one of its options, so it is told again when the page is told anything of them. A form that a person resets, with a `<button type="reset">`, is put by the browser back to what the attributes of its controls say, which is nothing for a control bound to a value: the window then puts the form back to what it starts with, as when its call commits, and tells each control what it holds.

A row with a key is the row that had that key at the paint before, wherever it stands now: it keeps its elements, and its instances keep their `own` values. While the rows come in the order they had, no key is worked out or looked for: a row that is the same value is found where the next row was, or a few places after when some went. From the first row that came or moved, the rows are found by their keys. Two rows of one key are two rows, the second told from the first by its place after it, and each keeps what is its own when the other goes. A row whose key says another thing is another row, and starts as one does. A row without a key is its place in the list.

What is drawn in one place, the children of an element or one row, is kept with that place: its nodes in the order they were drawn, the rows of each `s-for`, and the places of the instances that keep `own` values. A paint finds each node where the paint before left it, so no key is hashed, and what it does not find again goes with all that it held.

Measured by `cargo bench -p skelpy-web --bench window`, the window's work alone, on a screen whose rows each hold three elements:

| | 10 rows | 100 rows | when every row was drawn |
|---|---|---|---|
| a patch that changes one row | 4.2 µs | 5.1 µs | 19 µs and 165 µs |
| the last row moved before all the others | 6.2 µs | 15 µs | 20 µs and 173 µs |
| a key typed in an input that every row reads | 7.2 µs | 67 µs | 17 µs and 158 µs |
| a paint when nothing changed | 0.1 µs | 0.1 µs | 16 µs and 158 µs |
| the screen first drawn | 50 µs | 300 µs | 48 µs and 270 µs |

CI runs the bench, which fails when a hundred rows cost more than their bound times ten: five times for a row that changed or moved, three for a paint of nothing, fifteen where every row is drawn. A key typed draws every row that reads it, and each where it stands, which is why it costs less than half of what it did.

What this costs is paid once, where a screen is first drawn: a part says what it read as it ends, and the window keeps it, which makes the first paint of a hundred rows a ninth longer, 30 µs. The code that does it is 12 KB more of the window on the network, 393 KB where it was 381, which a browser asks for once and a phone's network of 1.6 Mbit/s carries in a twentieth of a second. Both are given for what every change after costs: each line of the table but the last, which are the work of a list patched, of a row that moves, of a key typed, and of a paint for nothing.

One line of the table pays for another. A patch makes a short list again whole, so one a row moved in has as many rows as before, each written over: the `s-for` takes the first for a row that changed, finds by its key that it is another row, and goes through its rows as it did, a fifth of a microsecond later, 6.2 µs where it was 6.0. That is given for the row that changed, which is most of what a list is sent: 4.2 µs where it was 4.4, 5.1 where it was 6.3 in a hundred rows, and no more in a list of any length. A long list is patched row by row, and a row that moved in one is a row that went and one that came, which costs what it did.

Beside what it draws, a paint tells the page what the window says of itself: that its link is slow, with the note of what the last patch cost, which is all `--slow` shows; that it looks at what it shows, under `skelpy dev`; and that it came to another place, where the page puts the focus at the start. The window says so when that is no more what the page was last told, and the page names itself again, by its `<title>` or its first heading, when a paint made or took away one of those or changed what the one it is named by says. A paint for one row then tells the page of that row and of nothing else. The page gives an element the children it is told by passing over those that stay at its start and at its end: a child put in, taken away, or put in place of another costs that child, and the children are put in order as a whole only when some of them moved among the others.

A paint that takes parts as they stood must leave what the paint that draws every part leaves. The tests of the window hold each paint to that (`crates/skelpy-web/tests/window.rs`): after every paint of every test, the window draws every part again, and neither the page nor what the window remembers for the paint after may differ, nor is a control told what it holds. Since the paint after goes by what is remembered, one paint that is right makes the next one right. The tests also count the parts each paint draws and the rows it goes through, so a part drawn for nothing, or a list gone through for one row, fails one as a part left stale does.

## How it is built

1. A `.skyview` is read as its two blocks: the setup by the parser of today, and the template into the tree a screen already has, with one new node, an element with its tag, its attributes, its bound attributes, its events, its directives, and its children; and `own`, `props`, and `params`. A component or a screen is named by its file, and found by its import, or in its folder.
2. The passes that read a screen's tree today read the element node too: names, kinds, what a screen reads and sends, totals, personal values, the map. Components are expanded with their props, their slots, and what falls through.
3. The runtime builds and patches elements in place of the nodes it draws today, and keeps `own` values by instance.
4. `check --fix` moves the old nodes to templates, and the examples, the projects, the guide, the reference, the pages of mistakes, and the measure's tasks are written again in templates.
5. The old nodes and looks are removed.
