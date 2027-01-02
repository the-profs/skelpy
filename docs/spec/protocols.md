# The protocols

Status: a specification, held by the tests and the conformance suite ([foundation roadmap](../foundation-roadmap.md),
step A4). What a server of Skelpy says with what reaches it: a window, the operator, another system through a gate,
another node of a cluster, a new version that takes its place, and an agent over MCP. A value in a body or a frame is
written as [the bytes of a value](values.md) says. What a call does, who may make it, and what a window is sent of the
state are the [reference](../reference.md)'s.

## Versions

| What | Its version |
| --- | --- |
| The page of a window | `page`: a hash of the version of Skelpy, the runtime of the window, and the page with its stylesheets; of a page of compiled screens, of the page, which names the module it is drawn with by its hash, and its stylesheets. A window of another `page` loads the page again. A window says it in its `hello`, and a page of compiled screens in the address of its socket, `/live?<page>` |
| The module of a compiled screen | `view`: a hash of the module, which a `snap` says of its screen. A window that has not the module of that `view` asks for it, and its page is not loaded again for it |
| What a window holds | `drawn`: a hash of what decides it, the program's screens, its flows, its views, its pures, its records and their migrations, and how its state starts; the log its commits are numbered in, by the salt of its root, which a log put back from a copy has another of; and the window's person. A window of another `drawn` is sent its screen whole. What a program says otherwise, as what an effect does, is not in it, so a server started again, or a version that changes only that, brings its windows up to date with a patch |
| MCP | `2026-07-28`, the version a client says in each request; and `2025-11-25`, `2025-06-18`, and `2025-03-26`, which a client chooses with `initialize` |
| The log | Its `format` ([the log](log.md)) |

The frames of a window, the requests of the operator, of a gate, and of a node, are of the version of the server
that answers them: a window of another version is told so by `page` and `drawn`, and the others are of one release.

## The routes

A server answers these paths itself; a screen's address starts with none of them, and the compiler says so.

| Path | What |
| --- | --- |
| `/live` | A window's socket; `/live?<page>` says the version of the page that opens it |
| `/operator` | The operator's route |
| `/account` | The page of the person of a device, and `POST /account/link`, `/account/join`, `/account/devices`, and `/account/others` |
| `/screens` | `GET /screens/<screen>.bin`: what a screen is, as a window draws it; `GET /screens/<screen>.<view>.js`, the module of a compiled screen; and `GET /screens/<screen>.<hash>.e.js`, what it gives the engine |
| `/front.<hash>.js` | The module of a page of compiled screens |
| `/engine.<hash>.js`, `/engine.<hash>.wasm` | What asks the engine an expression in such a page, and the engine |
| `/says` | `GET /says/<hash>/<language>.json`: the sentences Skelpy says of its own to a person, in a language |
| `/styles` | `GET /styles/<package>`: the stylesheet of a package the program uses |
| `/runtime.<hash>.js`, `/runtime.<hash>.wasm` | The runtime of a window: the script of the page, and the window it loads |
| `/app.css` | The program's stylesheet |
| `/assets` | A file a view imports, at an address with the first 12 hex digits of the SHA-256 of its bytes |
| `/gates` | `POST /gates/<gate>`: a message of another system |

A node of a cluster answers `/cluster/...` too. Any other path is a screen's address, which is answered with the page.
Of what is left, a request that is not `GET` or `HEAD` is answered 405, with `allow: GET, HEAD`.

An address holds at most 512 connections open, an address of IPv6 being the network of 64 bits it is in; behind a proxy
that is trusted, `SKELPY_TRUST_PROXY=1`, the proxy bounds them. The line and the headers of a request come whole within
30 s of its connection, or of the answer before it, or the connection is closed; its body has 10 s for each piece and
60 s in all, and is answered 408 when it is late and 413 when it is larger than its route takes. When the system gives
the server no more connections, it says so in its log and tries again after a moment.

`skelpy dev` answers 403 to a request whose `host` is a name of the internet, one with a dot that is no address, does not
end in `.localhost` or `.local`, and is not the one `--host` says: any site may give its name this machine's address, and
its page would then be the server's own origin to a browser. A built server, and one behind a proxy that is trusted,
answers to any name.

A page is never drawn in another site's frame and never read as another kind than it says, and the page of a window
that loads a runtime is never kept by a cache.
That page loads its script, `/runtime.<hash>.js`, which loads the window, compiled to WebAssembly, from
`/runtime.<hash>.wasm`: each at an address with the first 12 hex digits of the SHA-256 of its bytes, and the script,
which names the module, changes its address when the module does. Both are sent compressed as the request's
`Accept-Encoding` takes, Brotli first, then gzip, compressed once as the server was built, and both are kept a year,
since an address changes with its bytes: a visit after the first asks for the page alone. The page, which no cache
keeps, is what names them: the script in its `<script>`, and the module in a `<link rel="preload">`, so a browser asks
for the two at once and not for one after the other. An address under `/runtime.` that is neither is not found, as the
runtime of another build is to a page read before this one.

A server `skelpy build` made of a program whose screens are all compiled serves another page, which loads no runtime
([the compiled screens](../design/compiled.md#with-a-skelpy-server)). Its page names `/front.<hash>.js`, the module
of the page, in its `<script type="module">`, and, asked at the address of a screen, the module of that screen,
`/screens/<screen>.<view>.js`, in a `<link rel="modulepreload">`, so a browser asks for the two at once. `<hash>` and
`<view>` are the first 16 hex digits of the SHA-256 of the module. A window asks for the module of each screen it comes
to by the `view` its `snap` says, once. `/says/<hash>/<language>.json` is a record of JSON, a sentence for each word a
call may fail with and for `page` and `invalid`, in the language of the tag, or in English for a tag they are not
written in; the page names `/says/<hash>/` in the `data-from` of the element it says things in.

A screen with an expression its module does not compute, or that may stop as the module computes it, names a second
module, `/screens/<screen>.<hash>.e.js`, what it gives [the engine](../design/compiled.md#the-engine-as-a-reserve). A
window asks for it the first time the engine is asked, and it imports `/engine.<hash>.js`, which asks for
`/engine.<hash>.wasm`. When the screen asks the engine as soon as it is drawn, whatever it shows, the page names the two
modules in a `<link rel="modulepreload">` each and the engine in a `<link rel="preload" as="fetch" crossorigin>`. A
program none of whose screens may ask has none of these addresses.

Each of these is sent compressed as the runtime is and kept a year, and an address under `/says/` or `/engine.`, or of a
module under `/screens/`, that is none of this build is not found. One under `/front.` that is none of this build is the module of a page of
another version: it is answered with a module that loads the page again, once for an address, and that no cache keeps.

A compiled page is the same bytes for every device, so a browser keeps it, and asks each time whether it changed. It
is sent with `cache-control: private,no-cache`, so no cache but the browser's keeps what comes with the cookie of a
device, and with an `etag`, the first 12 hex digits of the SHA-256 of its bytes as they are sent, in quotes: each
encoding has its own. A request whose `If-None-Match` names that tag, alone or among others, weak or not, or is `*`,
and that comes with the cookie of its device, is answered 304, with `cache-control`, `etag`, and `vary` and no byte of
the page. A device that has no cookie is sent the page whole, with one. The page opens the socket of its window by a
script written in it, before its module is there, at `/live?<page>`, the version of the page
([a window](#a-window)): a browser shows a page it kept without asking when a person goes back to it, and such a
page of the version before is loaded again. The page itself, and each stylesheet, a built server sends
compressed too, whichever page it is; and a file a view imports that packs smaller, a stylesheet, a drawing of SVG, a
plain text, JSON, or a font of TrueType or OpenType, it compresses the first time it is asked for. `skelpy dev` sends
each as it is.

The module holds no time zones. A page whose program's window may read one, since a `Zoned` or a `Zone` is in a record, a shared
value, or a parameter of an effect, or is worked out outside the effects, says where they are in the `data-zones` of the
`<script>` of the runtime: `/zones.<hash>.txt`, with the first 12 hex digits of the SHA-256 of its bytes, a text of a
line for each zone, its name and when its offset changes from 1970 to 2100, compressed and kept as the module is. The
runtime asks for it beside the module, and gives it to the window before the first frame is read. Any other page says no
`data-zones`, and its window asks for none.

## A window

A window is the page of the server, which loads its runtime, and its socket. The person of a window is the device's,
by its cookie: `skelpy`, 32 small hex digits, 128 random bits, `HttpOnly`, `SameSite=Lax`, `Path=/`, and `Secure`
when the request came over https, to the server or to a proxy it trusts, `SKELPY_TRUST_PROXY=1`, that says so in
`x-forwarded-proto`. A page without the cookie is given one, and so is one whose cookie is anything else than 32 small
hex digits, which is no device.

`/live` is upgraded to a WebSocket when the request comes from the server's own origin and the address it comes from
has not opened too many: a request of another origin is answered 403, and one past the quota 429. Each frame is
binary and the bytes of one record, at most 2 MiB, the largest commit and room for the JSON around it; one larger, or that is not a value, closes the socket with 1003,
and a frame of text is not read. A record's `k` says what it is.

What follows `?` in the address of the socket is the version of the page that opens it, of which a server keeps 32
characters. The `hello` of a socket that said another version than the server's is answered `reload`, as a `hello` of
another `page` is; what a `hello` says of `page` goes before what its socket said, and a socket that said nothing is
of no version until its `hello` says one.

### A turn, and what a window may cost

A server runs what its windows, its operator, its gates, its nodes, and its clock ask one after another, in the order
it came, in turns. A turn runs what fell due on the clock and then what waits, until nothing does, or for four times as
long as the last turn waited for the disk, 10 ms at least and 100 ms at most, or until it made 16 MiB for the windows;
and then, once, what that made fall due at once, as the `after 0.ms` of a call, which is of the turn that asked for it.
At its end, what it committed is written with one wait for the disk, and only then are the windows sent what changed and
each call its answer. So a window that sends without end holds up another for a turn and for what it sent before it, and
no longer.

A window a call moved to another screen, `tell go`, is sent that screen at the end of the turn: whole and once, with
all the turn changed, what the call had the clock do at once in it, and the call's answer after it. So a window that
comes to a screen holds all of it when it draws it, and puts its focus by what is there. Only a turn that ended before
the clock ran, as one that had run its 100 ms, sends what the clock wrote in a `patch` after.

- **What is read of a window** is bounded: its next frame is read once those before it leave room, a sixteenth of 2 MiB
  each at least and their size when it is more, so 16 small frames wait to be run at once. The room of a call that
  another node runs is kept until that node answers. A window that sends faster waits in its own network.
- **What waits for a window** is bounded: past 1 MiB made for it that its socket has not taken, it is sent no patch, and
  the frames it sends wait unread. Once it has taken half, it is sent its screen whole, a `snap` of the state as it is
  then, when a patch was left out, and its frames are run. One frame goes past the bound, so a screen of any size is
  sent.
- **A window that is not there** is found: after 30 s without a word it is sent a ping, which a browser answers by
  itself, and one that answers nothing for 30 s more is gone from its screen, its `presence`, and the sockets its person
  holds. A connection that takes none of what is written to it for 30 s is cut.
- **A window the server closes** is gone at once: nothing it sends after is run, its connection is not read, and it is
  cut after 2 s whether or not its client closed too. A device signed out is closed with 1000, a window that sent what
  no window of the program sends with 1003, one whose screen is too large to write with 1009, every window with 1011
  when the log cannot be written, and with 1012 when a new version takes the server's place.

### What a window sends

| `k` | Fields | What it asks |
| --- | --- | --- |
| `hello` | `seq`, `base`, `hidden`, `path`, `trail`, `languages`, `kept`, `scrolls`, `drawn`, `page`, `modules` | To be where it was: the last commit it was sent, whether it has a screen drawn, whether its tab is hidden, its address and the addresses before it, the languages of its browser, the values of `keeps` that are no longer as its screen starts them, where it moved the rows of each flow, the versions it was drawn with, and whether it has the modules of its screens |
| `suspend` | | Nothing while its tab is hidden, and to be out of the `presence` of the others |
| `resume` | `seq` | What changed while it was hidden, and nothing when nothing did |
| `go` | `name`, `args`, `in` | To open a screen, in an organisation when it says one; with other arguments than the screen takes, or of other kinds, it `stays` |
| `visit` | `path`, `trail`, `back` | To open an address it was at, as the browser's back or forward |
| `back` | | To go back |
| `scroll` | `at`, `flow`, `offset`, `turn` | The rows of a flow from this place, by the name it holds them by; the patch that answers says the `turn` |
| `call` | `name`, `args`, `id`, `field`, `gen` | To call an effect; `id` is the window's own for the call, which the server keeps so that a call sent again is answered once; `field` and `gen`, of an input that calls as it is typed, the input and the turn of what was typed |
| `assign` | `at`, `name`, `value` | To set a value its screen keeps that the server reads, one of `tells` |
| `audit` | `lines` | Under `skelpy dev`, what the window found wrong with its page |
| `heard` | `heard` | Nothing: it says which answers the window heard, when nothing else it said did |

`hello` is the first a window says on a socket, and once more after `again`: until it does it is sent nothing of its
screen, what it sends is not run, and it is not there for the others. What changed since `seq` is found when `hello` is
run, and what the window holds besides is not known: it says none of it. A window whose tab is hidden when it connects
says so, and is answered as any other, and is then sent nothing until its `resume`. After a `hello` it sends again each
`scroll` and each `call` that was not answered.

A `hello` says of its fields only those the window has something of, and a server reads one that says nothing of a
field as none of it: a `seq` of zero, a `base`, a `hidden`, or a `modules` that is not so, and a `trail`, `languages`,
`kept`, `scrolls`, `drawn`, or `page` that holds nothing are left out. Its `path` is said whatever it is, the first
address as well, since a `hello` with no `path` asks for no place: the window stays where the server has it. The
`hello` of a page that opens a program at its first address is so its kind, its `path`, the languages of its browser,
and that it has the modules of its screens: 75 bytes from a browser of one language, where one that said every field
was 183.

A window that draws its screens from their [modules](../design/compiled.md#with-a-skelpy-server) says `modules: true`
in each `hello`: every `snap` it is sent until its next `hello` leaves out `ui`, `pures`, and `versions`, which the
module of the screen holds, and says all the rest. Any server answers so, whichever page it serves itself, as the page may be one
another server sent. A window that says nothing of it, as the window of today and a client that is not a browser, is
sent them.

Of the calls of an input that calls as it is typed, the server runs only the last, once the typing pauses, 40 ms and 350 under `--slow`, and answers an earlier one as done without running it. A `scroll` and an `assign` say in `at` the address the window was at, the `path` it was last sent, and one from another place than the window is at now is let go of, since the server sent it on meanwhile. A value a window sets that its screen does not keep, or not of its kind, closes it with 1003. What a window says, in the `args` of a `call` or a `go`, in the `value` of an `assign`, or in `kept`, is made the program's own before anything reads it: each record in it is named, at the version the program says, with its fields in their order, whatever the window said of it, and one that says a field twice is of no kind.

A value of `keeps` is the window's, and changes there: the server is told it as it changes only when it reads it, and else once, in the `kept` of a `hello`. A page loaded again for a new version says there what the page before it had set too, and each name once: what the window set since takes the place of what the page before had set, and at most a megabyte is said. A `call`, a `go`, a `visit`, a `back`, and an `assign` say in `set` how many values the window set by then, when it set one since it last said, and in `untold` the names of those the server is not told: what the program set of them before is older, and is let go of when the window was not sent it yet. The next frame the window is sent says that `set`, and until one does, what a frame says of a value the window set is older than what the window holds.

A `call`, a `go`, a `visit`, a `back`, an `assign`, and a `heard` say in `heard` the ids of the calls whose answers the
window heard since it last said so, 64 at most in one message and the others in the next. It sends none of those calls
again, so the server lets go of their ids, which it keeps to answer a call sent again without running it twice: a
server holds the ids of the calls whose answers are on their way, and not of every call it answered. A window says
them with the next thing it says; in a `heard` of their own a second after an answer, when it said nothing since;
before a `suspend`, as a tab that is hidden may say nothing more; and after a `hello`, with the calls it sends again
or by themselves, those it heard as the connection was lost and, once more, the last 64 it said: a server that stopped
reads the calls since its last checkpoint from their events, their ids with them. The server reads `heard` before
what the message asks. An id no window says it heard is let go of thirty days after its call was answered.

### What a window is sent

| `k` | Fields | What it says |
| --- | --- | --- |
| `snap` | as below | The screen whole |
| `patch` | as below | What changed |
| `ok` | `id` | The call of that `id` was done |
| `fail` | `id`, and `reject`, `err`, or `failure` | It was not: what the program said when it refused it, which is for the person; what the effect gave in its `err(why)`, a value for the page that reads it, `refusal`; or the word it failed with, one of `forbidden`, `busy`, `quota`, `unavailable`, and `too_few`, for which the window has a sentence |
| `stays` | | The page it asked for, by a `go`, a `visit`, a `back`, or the `path` of its `hello`, or that its call sent it to, is none of the program's or is not open to this person, and the window is where it was, or at the first screen |
| `tell` | `op`, `arg`, `args` | A gesture an effect told the window: `focus`, `scroll`, or `download`; where a `go` or a `back` takes it is a `snap`, as is any screen it comes to |
| `reload` | | Its page is of another version: it loads the page again, keeping what was typed |
| `again` | | Under `skelpy dev`, the program was swapped: it says `hello` again, as on a new socket, and what it sent before is not read |
| `mistake` | `said` | Under `skelpy dev`, what is wrong with the program as it is written now, or nothing once it is mended |

A `snap` and a `patch` say `screen`, its name; `seq`, the commit the window is brought up to; `set`, the last
the window said, when it did since the frame before; under `skelpy dev`, `bytes`, the size of the last commit's patch,
`slow`, whether the server is `--slow`, and `fields`, `flows`, and `effects`, what the last commit changed and which
effect made it; `scrolls`, where the rows start of each flow the window moved, and `starts`, of a flow `from end` it did not,
which a `patch` says of those the window was sent rows of since its `hello`, any other starting where it did;
`own`, of each `presence` that reads true since another window's is, what this one holds; `open`, the effects whose messages this person sent are not all delivered yet; `forgotten`, when
its person is; and `texts`, the texts of its language, with `language`, its tag, when they are new to it: each `t:<set>:<key>` a list of texts and of the places of arguments, or, of a text counted by one, `{by, language, forms}`, the place of the argument, the language whose rule chooses the form, and the list of each form. A `snap` of a program without texts says the `language` of its `sky.json`, when that says one. A `snap` adds `path`, the window's
address; `env`, the values the screen reads, each as the window may see it, and of `presence` the fields it reads, when it reads any; `keeps`, the names of its `local`s and `presence`s; `tells`, those of them the server reads, each `presence` and each `local` that the arguments of a flow, a total, the language of the texts, or `back` read; when the window is where it was, `env` leaves out the others of `keeps`, which stay as the window holds them, but for one the program set since; for a window that did not say it has the `modules` of its screens, `ui`, the screen's nodes, `pures`, the pures
the screen runs, and `versions`, the version of each record the two make, or a widget of the screen gives, that is not at its first, by its name, when there is any: a window makes such a record at that version; and `audit` under `skelpy dev`. A `patch` adds `changed`, the values that changed, and `cause`, under
`skelpy dev`, the effect and who called it, with each value before and after. Of a flow, `changed` says the rows whole
when the server has sent the window none of it since its `hello`, and else what changed of them, `{k: "delta", drop, upsert, place?, at?,
order?}`, and nothing when they did not; a window's own patch, after it typed or scrolled, says the flows whose rows or
arguments read what it set, or the flow it scrolled, so, and not the others, says nothing of the commits it was not sent
yet, and leaves `seq` as it was. A row answers to a key, its `id`, or the
row itself when it has none, which a delta sends as it is, a value and not a text. A window keeps the rows it holds
where they are, drops those whose keys `drop` says, puts each row of `upsert` in the place of the row of its key, or
last when it holds none, and then, when the delta says `place`, puts the row of each key of `place` at the index of
`at`, the same place in its list, among the rows it holds after, the others filling the places left in the order they
had: the server says the place of a new row that does not go last and of the fewest rows kept that moved, those
outside a longest run of rows that kept their order. When most rows moved, the delta says `order` instead, the key of
every row in its order, and a row it does not name goes last. A map and a set of the state are said so too, whole when
the window holds none of it yet, and else as `{k: "delta", drop, upsert}`: the keys gone, and each entry made or changed, a
tuple of its key and its value, or what a set holds. One sent after a move says `nav`, how the
browser's history moves: `push`, `back`, `restore`, or `replace`; a `snap` that answers a `hello` of another `drawn` or of no screen says `drawn`, and `page` to a window whose socket did not say the version of its page. A `snap` of a server whose page is of compiled screens says `view`, the version of the module of its screen. A server that says no cause, a built one, sends the commits of a turn, those whose calls came together, as one `patch`, whose `seq` is the last of them and whose `changed` is what they changed together; a window is sent the `ok` of its call after the patch that holds what the call committed. It sends a window no patch when nothing the window is shown changed: a window learns nothing of the others' commits it does not see, neither what they were nor when, and its `seq` is the last commit it was sent something with.

A window holds the rows of a flow by a name, in `env`, `changed`, `scrolls`, and `scroll`: the flow's; `@2`, `@3`, and so
on after it for the rows of each other set of arguments the screen draws it with, in the order the screen writes them;
and, when an argument reads a row the flow is drawn inside, for each value of the arguments that do, a `=` after it and
the hex of the bytes of their list. Rows of a name with a `=` that are drawn no more are sent as none, and let go of.
The server does not know which of them a window holds that connected again, so the first patch that says rows of such a
draw says every row there is of it, and names it in `whole`, by what comes before the `=`: the window lets go of the rows
of that draw the patch does not say.

What the window says of a value it set is newer than what a frame says of it until one says its `turn` in `set`. A window
that is sent a patch that is not of what it holds, one of another screen, or a delta of a name it holds nothing of or that
drops or places a row or an entry that is not there, takes none of it: it asks for its screen whole, with a `hello` of
no `seq` and no `path`, and reads no patch until that comes.

A frame of a screen leaves out what there is none of, and a window reads one that says nothing of a field as none of
it: `open` when no effect of the person is, `forgotten` when the person is not, `scrolls` and `starts` when the window
moved no rows, `keeps` and `tells` when the screen keeps nothing or the server reads none of it, and `changed` when
nothing did. So a `patch` that says nothing changed is its kind, its `screen`, and its `seq`, 51 bytes and the name
of the screen, where one that said each of them empty was 111; it is worked out once for the windows it is sent to,
and each is sent it as its own, of its screen and of where it put its rows.

### The nodes of a screen

`ui` is a list of nodes, and `/screens/<screen>.bin` the same of a screen, each a record whose `k` says what it is:

| `k` | Fields |
| --- | --- |
| `text` | `parts`: each `{k: "lit", s}` or `{k: "expr", e}` |
| `if` | `cond`, `then`, `else` |
| `for` | `item`, `flow`, `by`, `args`, `key`, `source`, `children`: `flow` is the name the rows are held by, and `by`, when it is there, the arguments whose values come after it |
| `el` | `tag`, `attrs` (each `{name, parts, bound}`), `on` (each `{event, action, when}`), `model` (`{name, fields, kind, maybe, tags, cur}`, or none: `fields` the field it is bound to, and the one of the record that holds, when it is not the value itself; `kind` being `Text`, the name of a kind of number, `Date`, `TimeOfDay`, `Duration`, `Zone`, `Bool`, or `Id`, by which the window reads what is typed or ticked, `Money`, an amount of `cur`, or `Tag`, one of `tags`; and `maybe` when it is an `Option` of that, none when the control is empty), `scroll` and `scroll_by`, as `flow` and `by` of a `for`, `form`, `live`, `resets` (each `{name, init}`), `children` |
| `given` | `owns` (each `{name, init}`), `children`: a component's own values, which the window keeps for it |
| `widget` | `name`, `address`, `props` (each `{name, expr}`), `on` (each `{event, params, reads, action}`: the names of its parameters, and the kind that the list of what `emit` gives is [read as](#the-kinds-json-is-read-as)), `attrs` |

An action is `{k: "back"}`; `{k: "assign", name, expr}`; or `{k, name, args, in}`, `k` `call` or `go`. An expression is
a record whose `k` is its kind, as the parser reads it. One with a number in `once`, a `derived` or what a component is
given for a prop, gives the same value as every other of that number while the names they read are as they were. The
body of a pure, an expression in it, and a line of it say in `line` the line of the file it is written on, when that is
not the line of what is around it, and in `file` its file, or none for the file the program starts from, when that is
another: a pure that stops says where, as on the server. What is around a body is line 1 of that first file. An
expression of a screen outside its pures says neither:

| `k` | Fields |
| --- | --- |
| `int`, `text`, `bool` | `n`, `s`, `v` |
| `number` | `n`: a value written in the program that is no `Int`, a number of another kind, a `Duration`, as `10.min` is, or the `Time` of `Time.epoch` |
| `pattern` | `s`: a pattern of a text, as the program writes it |
| `money` | `cents`, `cur` |
| `interp` | `parts`, as a text's |
| `name` | `n` |
| `pending` | `name`; `args`, what the calls it is of were given first |
| `refusal` | `name`; `args`, what the calls it is of were given first; `err`: whether it is what the effect gives as its `err`, and no text |
| `offline`, `none` | |
| `phrase` | `set`, `key`, `args`: a text of the view's languages |
| `forgotten` | `subject` |
| `related` | `who`, `row`, `relation`, `roles` |
| `list` | `xs` |
| `tuple` | `xs`, the values of its places in order |
| `entries` | `xs`, a map as it is written: each key, and its value after it |
| `unop` | `op`, `a` |
| `binop` | `op`, `a`, `b` |
| `preview` | `name`, `args` |
| `field` | `a`, `name`: a field of a record, or, in digits, the place of a tuple, `0`; `maybe`, when `a` is an `Option`, whose field it then is; and `blank`, when the field is a person's: the expression it reads as once forgotten, so a window reads it as the server does |
| `index` | `a`, `i` |
| `some`, `ok`, `err` | `value` |
| `tag` | `name`, `args`: a tag that holds values |
| `record` | `name`; `fields`, each `{name, value}`, and `copied` of one that is the field of the record `..order` names, so that a window copies that record as the server does |
| `try` | `value`: a `?` after it |
| `is` | `a`, `pat`, `name`: `pat` is `none`, `some`, `ok`, `err`, or `tag`, whose `name` is the tag's and whose `names`, when it says any, are those of what it holds, or `held`, which holds of anything and names it |
| `call` | `name`, `args` |
| `rows` | `name`, `by`: the rows of a flow drawn for each value of `by`, which the window holds by a name of its own for each |
| `method` | `recv`, `name`, `args`; `text`, when it is a method of a text that a list has too; and `reads` of `Json.read`, the kind it [reads](#the-kinds-json-is-read-as) |
| `if` | `cond`, `then`, `else` |
| `match` | `of`, what is matched; `held`, the name it has in `body`, or none when it is a name itself; `body`, its cases, each an `if` in the `else` of the one before |
| `unmatched` | The end of the `body` of a `match`: what a forgotten value no case takes gives, forgotten |
| `currency` | `a`, `cur` |
| `range` | `from`, `to` |
| `block` | `lines`: the lines between the braces of a pure, a function, or a branch, the last of which gives the value |
| `function` | `params`, the name of each value it is given; `body` |
| `apply` | `of`, `args`: a call of a function that a name holds |
| `declassify`, `asked` | What only an effect evaluates, which says nothing of itself |

A line of a `block` is a record too:

| `k` | Fields |
| --- | --- |
| `let`, `var`, `set` | `name`, `value`: a name, a name that lines change, and a change of one |
| `if` | `cond`, `then`, `else`: the lines of each |
| `for` | `item`, `list`, `lines` |
| `while` | `cond`, `lines` |
| `value`, `return` | `value` |
| `break`, `continue`, `unmatched` | |

### The kinds JSON is read as

What a pure or a widget reads JSON as is a tuple of two: the kind, and the list of the records and the enums it holds,
however far in, each once. A kind is a list of its name and of the kinds it holds, `["Map", ["Text"], ["Int"]]`, with
`()` the name of a tuple and `["Money", "EUR"]` an amount; and one of the program is its place in that list, a number
from 0, so a kind may hold itself. A record or an enum is a tuple of four: its name in a value, as `shapes.Tile`; the
name that a mistake says, `Page[Tile]`; whether it is a record; and its parts, each a tuple of two, a field with its kind,
in the order of their names, or a tag with the list of the kinds of what it holds.

## The person of a device

`/account` is the page of the person of a device. Each `POST` under it comes from the server's own origin, and answers
JSON:

| Path | Body | Answer |
| --- | --- | --- |
| `/account/link` | | `{code, minutes}`: a code of ten characters, `ABCDE-FGHJK`, of the 32 that are not mistaken for others, that makes another device this person, for five minutes, once; 409 for a device with no person yet |
| `/account/join` | `{code}` | The cookie of the code's person; 404 for no such code, 413 for a body past 4 KiB, 429 after too many wrong ones |
| `/account/devices` | | `{devices}`: each device of the person, this one first, and when it was last seen |
| `/account/others` | `{device}` | `{gone}`: the devices signed out, the one named, or every other one; on a cluster `waiting` too, the nodes that have not answered yet and are told until they do |

## The operator

`POST /operator` carries one value, at most 1 MiB. It is taken from this machine with the token of the log's lock in
`x-skelpy-operator`, or from anywhere with a stamp that signs it; anything else is answered 403.

| Value | What | Answer |
| --- | --- | --- |
| `{effect, args, in, stamp}` | A call of an effect as the operator, in an organisation when `in` says one | `{ok, failure, reject, result, held, erasing}`: `result` as text; after a `forget`, `held`, whether this log held anything personal of the person or a key of theirs, and `erasing`, the services, and the nodes of a cluster, `node b`, that did not say within five seconds that they deleted the person |
| `{read, args, stamp}` | A read of an agent: `state`, `events`, `logs`, `status`, or `why`, with texts for its arguments | `{ok, value}`; of a server that hosts several nodes, each event of `events` says its `node`, a line of `why` says an event by its node and its number there, `core-2 #12`, the events after a number are asked of one node, named third in `args`, and `status` says the events of each under `nodes` and, of what waits, the node it waits `on` |
| `{op: "operator-link"}` | A code that makes a window the operator, from this machine only | `{ok, code, minutes}` |
| `{op: "operator-unlink"}` | Every window that is the operator made a stranger, from this machine only | `{ok, gone}`, and `waiting` as above |
| `{op: "copy", dest}` | The log copied to `dest`, from this machine only | `{ok, bytes, path}`, and, when the copy that was there holds what this one does not, `kept`, where it is now, and `kept_to`, its last event; of a server that hosts several nodes, `dest` is a folder with the copy of each log under its node's name, `bytes` those of them all, and `nodes` says of each `{node, path}`, with its `kept` and `kept_to` |

A stamp is `{key, nonce, time, signature}`: the id of an active key of `sky.operator.json`; a word used once; the time
in milliseconds since 1970, within five minutes of the server's clock and not before it started; and the HMAC-SHA-256,
as hex, keyed with the key's secret, of the effect, or the read, a `.`, the SHA-256, as hex, of the bytes of the list of
its arguments, a `.`, the time, a `.`, the word, and, with `in`, a `.` and the hex of the organisation.

### A new version

A server that holds a log answers, on loopback and a port of its own, in clear, the version that takes its place, which
says the token of the lock in `x-skelpy-operator` and asks its steps on one connection. The lock says this port as
`control`. `POST /operator` is answered there too, as on the port the server listens on: the commands of this machine ask
it there, whichever address the server listens on, and whether or not it serves TLS.

- `POST /let-go` is answered once the server let go of the log. It serves meanwhile: a call that has the answer of
  another system, or waits for one, ends first, and a call that asked nothing yet asks nothing, and is run by the new
  version. A call does not wait for the writes to databases, which are done once by their keys by either server. When
  they do not end in five minutes, the answer is 503 and the server goes on. Under `skelpy dev`, a program saved
  meanwhile runs, and the calls and the wait go on in it. From the answer on what comes is held, and no process but the
  new version takes the log ([the lock](log.md#the-lock)).
- `POST /resume` opens the log again, for the old one to go on with what it held. The old one does so by itself when
  the connection closes before `done`, as when the new version was killed, once that one holds the log no more. When the
  new one wrote to the log, or it does not open, the old one has no state to go on with, and ends.
- `POST /done` stops the old one listening, and it is answered then. The windows close with 1012, to connect to the new
  one, and each request held, one whose body it was still reading, or whose call had not run, is sent on to the new one
  and answered with its answer, one of the operator on this machine too, as the new one takes the token the old one had;
  another node's is answered 503, and sent again by that node. The old one ends when it
  has answered every request, 30 s after at most.

## A gate

`POST /gates/<gate>` carries JSON, at most 2 MiB: `{key, call, args}`, a key of 1 to 256 characters that the call is
run once for, the effect, one the gate lists, and its arguments, each a text. `x-skelpy-signature` is the
HMAC-SHA-256, as 64 hex digits, of the body as it is sent, keyed with the gate's secret. The answer is JSON:

| Status | Body | When |
| --- | --- | --- |
| 200 | `{ok: true, result}`, or `{ok: true, duplicate: true}` | It ran, or ran before by that key |
| 200 | `{ok: false, reject}` | Its effect refused it, for good |
| 403 | `{ok: false}` | It is not signed so |
| 400 | `{ok: false, failure}` | It does not say what to call, or not so |
| 503 | `{ok: false, failure}`, with `retry-after: 1` | It did not run to its end, as when its effect stopped at a division by zero, the gate has no secret, or the disk is full: it may be sent again later, by the same key, which was not taken |

On a node of a cluster, a message whose effect's domain another node holds is sent on to that node with its key, and taken there once for it, whichever node it reached; when that node does not answer, the answer is 503, and the message is sent again later. A gate has the same identity on every node and in every log, as the clock and the operator have.

## A cluster

The nodes of a cluster are listed in `SKELPY_NODES`, `a=https://one.example:8080,b=https://two.example:8080`, each a
name and an address, and each server is told the node it is in `SKELPY_NODE`, or the nodes it hosts, with a comma
between them and one address in the list, and the cluster's key, at least 32 characters, in `SKELPY_CLUSTER_KEY`. What
two nodes of one server say to each other is not sent. A request of a node to one of another server is a `POST` whose
body is one value, at most 256 MiB, with:

| Header | What |
| --- | --- |
| `x-skelpy-node` | The node that sends it, which is in the list and is not one the server it is sent to hosts |
| `x-skelpy-to` | The node it is for, which that server hosts |
| `x-skelpy-time` | Its time, in milliseconds since 1970, within five minutes of the other's |
| `x-skelpy-word` | 32 small hex digits used once |
| `x-skelpy-body` | The SHA-256 of the body, as hex |
| `x-skelpy-signature` | The HMAC-SHA-256, as hex, keyed with the cluster's key, of the name of the node that sends it, a byte 0, the name of the node it is for, a byte 0, the path, a byte 0, the time, a byte 0, the word, a byte 0, and `x-skelpy-body` as it is written |

Anything else is answered 403, with nothing said of why, before any of the body is read; and so is a body that is not
of the hash that was signed.

A node counts how far a copy is by two numbers: the opening of the sender's log, drawn at random each time a process
opens it, and the sender's last commit. The commits of a log put back from a copy are counted again from before, so a
number of one opening says nothing of another, and a copy of another opening is taken whole, whatever its number.

| Path | Value | Answer |
| --- | --- | --- |
| `/cluster/accept` | `{group, job}`: a message handed to the node of its effect's domain, as a checkpoint keeps it ([the log](log.md)) | `done`, `duplicate`, `held`, or `retry`, the last two when it is to be handed again, after 100 ms and twice as long each time up to 2 s; for a `job` of the kind `signout`, a space and how many devices it signed out too |
| `/cluster/copy` | `{opened, since, seq, whole, values, rows}`: what the sender holds, from the commit after `since` or whole; `rows`, each `{name, id, row}` | How far the copy now is: `opened`, a space, and `seq` |
| `/cluster/presence` | The sender's windows that are present, each `{name, id, screen, args, tenant, presence}` | |
| `/cluster/call` | `{effect, caller, args, callId, tenant}`: a call of a domain this node holds, as the person who made it, once by `callId`, so it is sent again when it was not answered | `{ok, failure, reject, result, opened, seq, told}` |
| `/cluster/account` | `{key, make}`: the hash of a device's token, and whether a new device is made a person | Some person, or none |
| `/cluster/join` | `{code, address}`: a code of `/account` and the address that gave it, asked of the node that counts for the address, the one the address falls on; or `{code}`, asked by that node of the one the code is on | Some person, none, or `busy` |
| `/cluster/devices` | `{id}` | JSON: the person's devices |
| `/cluster/gate` | `{gate, effect, args, key}`: a gate's message another node took, whose effect's domain this node holds | `{ok, failure, reject, result, duplicate}` |
| `/cluster/heard` | `{calls}`, each `{caller, id}`: calls the sender sent here by `/cluster/call` whose answers were heard, by the window that made each, or by the sender itself for a call it gave the `callId`; their ids are let go of here | |

`told`, of a call that was done, is what it tells the window that made it, in order, each `{op, arg, args, tenant}`: a gesture, `go` and
`back` among them, or `set`, a value the window keeps, named by `arg`, with its value in `args`. The node of that window does
them there.

### Where a domain is

Every node places a domain alike, from the names of the nodes and from nothing else. A domain is a number of 64 bits:

| Domain | Its number |
| --- | --- |
| A row, a domain of several rows by its root, an organisation, or what a call does as its caller, by an `Id` | The first eight bytes of the `Id` and its last eight, each a number with its first byte the highest, one XOR the other |
| A group of names kept together | The number of the text `group:` and the group's name |
| A job of `every` that touches no domain | The number of the text `group:every:` and the job's key |
| A device's account, and a code of `/account` | The number of the text `account:` and what the log keeps of the token or of the code, its hash as hex |
| What is counted of an address | The number of the text `address:` and the address |

The number of a text is FNV-1a of 64 bits over its bytes in UTF-8: from `0xCBF29CE484222325`, for each byte, XOR the
byte, then times `0x100000001B3`, the 64 low bits kept. A number is stirred by the last step of SplitMix64, each product
kept to 64 bits: `x = (x XOR (x >> 30)) * 0xBF58476D1CE4E5B9`, `x = (x XOR (x >> 27)) * 0x94D049BB133111EB`, and
`x XOR (x >> 31)`. A node's own number is that of its name, stirred, and its score with a domain is its number XOR the
domain's, stirred. The node that scores highest holds the domain, and of two that score the same, the one whose name
is first. The nodes of a server alone on `SKELPY_CORES` cores are named `core-1`, `core-2`, and so on, and their logs
are in folders of those names in the server's, beside a file `cores` that holds the count as digits
([the logs of several nodes](log.md#the-logs-of-several-nodes)).

## MCP

`skelpy mcp` serves the language to an agent over standard input and output: JSON-RPC 2.0, one message to a line. A
request of version `2026-07-28` says it in `_meta`, `io.modelcontextprotocol/protocolVersion`, and is answered with
`resultType` `complete`; `server/discover` answers the versions, the capabilities, and the instructions. A client of an
earlier version starts with `initialize`. The methods are `ping`, `tools/list`, `tools/call`, `resources/list`,
`resources/templates/list`, `resources/read`, `prompts/list`, and `prompts/get`; a resource is a section of the
documentation, `skelpy://docs/<section>`, and the prompt is `write_program`. The tools:

| Tool | What |
| --- | --- |
| `list_sections`, `get_documentation` | The documentation, by section |
| `check`, `test`, `map`, `surface`, `processing`, `security`, `why` | The commands of the same names, on a program under the folder |
| `server_state`, `server_events`, `server_log`, `server_status` | What a running server holds, read through its operator's route |
| `server_call`, `server_forget` | A call as the operator and a forget, each run once a person says yes through the protocol's request for input |

## Limits

| What | At most |
| --- | --- |
| A frame of a window | 2 MiB |
| The frames of a window waiting to be run | 16, and 2 MiB |
| What waits for a window its socket has not taken | 1 MiB, and one frame |
| The windows of an address, and of a person | 200, and 16 |
| The connections of an address | 512 |
| A post of `/account` | 4 KiB |
| A request of the operator | 1 MiB |
| A message through a gate | 2 MiB, and a key of 256 characters |
| A request between nodes | 256 MiB |
| How far two clocks of a cluster may differ, and a stamp of the operator from the server's | 5 minutes |
| An address a window says, and the addresses before it | 8 KiB, and 64 |
