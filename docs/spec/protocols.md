# The protocols

Status: a specification, held by the tests and the conformance suite ([foundation roadmap](../foundation-roadmap.md),
step A4). What a server of Skelpy says with what reaches it: a window, the operator, another system through a gate,
another node of a cluster, a new version that takes its place, and an agent over MCP. A value in a body or a frame is
written as [the bytes of a value](values.md) says. What a call does, who may make it, and what a window is sent of the
state are the [reference](../reference.md)'s.

## Versions

| What | Its version |
| --- | --- |
| The page of a window | `page`: a hash of the version of Skelpy, the runtime of the window, and the page with its stylesheets. A window of another `page` loads the page again |
| A program's screens | `drawn`: a hash of the screens of the program as a window draws them. A window drawn with another is sent its screen whole |
| MCP | `2026-07-28`, the version a client says in each request; and `2025-11-25`, `2025-06-18`, and `2025-03-26`, which a client chooses with `initialize` |
| The log | Its `format` ([the log](log.md)) |

The frames of a window, the requests of the operator, of a gate, and of a node, are of the version of the server
that answers them: a window of another version is told so by `page` and `drawn`, and the others are of one release.

## The routes

A server answers these paths itself; a screen's address starts with none of them, and the compiler says so.

| Path | What |
| --- | --- |
| `/live` | A window's socket |
| `/operator` | The operator's route |
| `/account` | The page of the person of a device, and `POST /account/link`, `/account/join`, `/account/devices`, and `/account/others` |
| `/screens` | `GET /screens/<screen>.bin`: what a screen is, as a window draws it |
| `/styles` | `GET /styles/<package>`: the stylesheet of a package the program uses |
| `/runtime.js` | The runtime of a window |
| `/app.css` | The program's stylesheet |
| `/assets` | A file a view imports, at an address with the first 12 hex digits of the SHA-256 of its bytes |
| `/gates` | `POST /gates/<gate>`: a message of another system |

A node of a cluster answers `/cluster/...` too. Any other path is a screen's address, which is answered with the page.
Of what is left, a request that is not `GET` or `HEAD` is answered 405, with `allow: GET, HEAD`.

A page is never kept by a cache, never drawn in another site's frame, and never read as another kind than it says.
The `/runtime.js` of the Rust build loads the window, compiled to WebAssembly, from `/runtime.<hash>.wasm`, at an
address with the first 12 hex digits of the SHA-256 of its bytes. Both are sent compressed as the request's
`Accept-Encoding` takes, Brotli first, then gzip, compressed once as the server was built; `/runtime.js` is never kept
by a cache, and the module is kept a year, since its address changes with its bytes.

The module holds no time zones. A page whose program's window may read one, since a `Zoned` is in a record, a shared
value, or a parameter of an effect, or is worked out outside the effects, says where they are in the `data-zones` of the
`<script>` of `/runtime.js`: `/zones.<hash>.txt`, with the first 12 hex digits of the SHA-256 of its bytes, a text of a
line for each zone, its name and when its offset changes from 1970 to 2100, compressed and kept as the module is. The
runtime asks for it beside the module, and gives it to the window before the first frame is read. Any other page says no
`data-zones`, and its window asks for none.

## A window

A window is the page of the server, which loads `/runtime.js`, and its socket. The person of a window is the device's,
by its cookie: `skelpy`, 32 small hex digits, 128 random bits, `HttpOnly`, `SameSite=Lax`, `Path=/`, and `Secure`
when the request came over https, to the server or to a proxy it trusts, `SKELPY_TRUST_PROXY=1`, that says so in
`x-forwarded-proto`. A page without the cookie is given one.

`/live` is upgraded to a WebSocket when the request comes from the server's own origin and the address it comes from
has not opened too many: a request of another origin is answered 403, and one past the quota 429. Each frame is
binary and the bytes of one record, at most 2 MiB, the largest commit and room for the JSON around it; one larger, or that is not a value, closes the socket with 1003,
and a frame of text is not read. A record's `k` says what it is.

### What a window sends

| `k` | Fields | What it asks |
| --- | --- | --- |
| `hello` | `seq`, `base`, `path`, `trail`, `languages`, `kept`, `scrolls`, `drawn`, `page` | To be where it was: the last commit it drew, whether it has a screen drawn, its address and the addresses before it, the languages of its browser, the values of `keeps` that are no longer as its screen starts them, where it moved the rows of each flow, and the versions it was drawn with |
| `suspend` | | Nothing while its tab is hidden |
| `resume` | `seq` | What changed while it was hidden, and nothing when nothing did |
| `go` | `name`, `args`, `in` | To open a screen, in an organisation when it says one |
| `visit` | `path`, `trail`, `back` | To open an address it was at, as the browser's back or forward |
| `back` | | To go back |
| `scroll` | `at`, `flow`, `offset`, `turn` | The rows of a flow from this place, by the name it holds them by; the patch that answers says the `turn` |
| `call` | `name`, `args`, `id`, `field`, `gen` | To call an effect; `id` is the window's own for the call, which the server keeps so that a call sent again is answered once; `field` and `gen`, of an input that calls as it is typed, the input and the turn of what was typed |
| `assign` | `at`, `name`, `value`, `gen` | To set a value its screen keeps: a `local`, or a `presence` |
| `audit` | `lines` | Under `skelpy dev`, what the window found wrong with its page |

Of the calls of an input that calls as it is typed, the server runs only the last, once the typing pauses, 40 ms and 350 under `--slow`, and answers an earlier one, and one an `assign` with a later `gen` made stale, as done without running it. A `scroll` and an `assign` say in `at` the address the window was at, the `path` it was last sent, and one from another place than the window is at now is let go of, since the server sent it on meanwhile. A value a window sets that its screen does not keep, or not of its kind, closes it with 1003.

### What a window is sent

| `k` | Fields | What it says |
| --- | --- | --- |
| `snap` | as below | The screen whole |
| `patch` | as below | What changed |
| `ok`, `fail` | `id`, `failure` | How the call of that `id` ended, and why it failed or was refused |
| `tell` | `op`, `arg`, `args` | A gesture an effect told the window: `focus`, `scroll`, `go`, `back`, or `download` |
| `reload` | | Its page is of another version: it loads the page again, keeping what was typed |
| `again` | | Under `skelpy dev`, the program was swapped: it says `hello` again, as on a new socket, and what it sent before is not read |
| `mistake` | `said` | Under `skelpy dev`, what is wrong with the program as it is written now, or nothing once it is mended |

A `snap` and a `patch` say `screen`, its name; `seq`, the last commit; `bytes`, the size of that commit's patch; `slow`,
whether the server is `--slow`; `mode`; `fields`, `flows`, and `effects`, what the last commit changed and which effect
made it; `scrolls`, where the rows start of each flow the window moved, and `starts`, of a flow `from end` it did not;
`own`, of each `presence` that reads true since another window's is, what this one holds; `open`, the effects whose `allow` holds for the window; `forgotten`, whether
its person is; and `texts`, the texts of its language, with `language`, its tag, when they are new to it: each `t:<set>:<key>` a list of texts and of the places of arguments, or, of a text counted by one, `{by, language, forms}`, the place of the argument, the language whose rule chooses the form, and the list of each form. A `snap` adds `path`, the window's
address; `env`, the values the screen reads, each as the window may see it, and of `presence` the fields it reads; `keeps`, the names of its `local`s and `presence`s; `ui`, the screen's nodes; `pures`, the pures
the screen runs; and `audit` under `skelpy dev`. A `patch` adds `changed`, the values that changed, and `cause`, under
`skelpy dev`, the effect and who called it, with each value before and after. Of a flow, `changed` says the rows whole
when the window holds none of it yet, and else what changed of them, `{k: "delta", drop, upsert, place?, at?,
order?}`, and nothing when they did not; a window's own patch, after it typed or scrolled, says the flows whose rows or
arguments read what it set, or the flow it scrolled, so, and not the others. A row answers to a key, its `id`, or the
row itself when it has none, which a delta sends as it is, a value and not a text. A window keeps the rows it holds
where they are, drops those whose keys `drop` says, puts each row of `upsert` in the place of the row of its key, or
last when it holds none, and then, when the delta says `place`, puts the row of each key of `place` at the index of
`at`, the same place in its list, among the rows it holds after, the others filling the places left in the order they
had: the server says the place of a new row that does not go last and of the fewest rows kept that moved, those
outside a longest run of rows that kept their order. When most rows moved, the delta says `order` instead, the key of
every row in its order, and a row it does not name goes last. One sent after a move says `nav`, how the
browser's history moves: `push`, `back`, `restore`, or `replace`; one sent after a `hello` says `page` and `drawn`. A server that says no cause, a built one, sends the commits of a turn, those whose calls came together, as one `patch`, whose `seq` is the last of them and whose `changed`, `fields`, and `flows` are what they changed together; a window is sent the `ok` of its call after the patch that holds what the call committed.

A window holds the rows of a flow by a name, in `env`, `changed`, `scrolls`, and `scroll`: the flow's; `@2`, `@3`, and so
on after it for the rows of each other set of arguments the screen draws it with, in the order the screen writes them;
and, when an argument reads a row the flow is drawn inside, for each value of the arguments that do, a `=` after it and
the hex of the bytes of their list. Rows of a name with a `=` that are drawn no more are sent as none, and let go of.

### The nodes of a screen

`ui` is a list of nodes, and `/screens/<screen>.bin` the same of a screen, each a record whose `k` says what it is:

| `k` | Fields |
| --- | --- |
| `text` | `parts`: each `{k: "lit", s}` or `{k: "expr", e}` |
| `if` | `cond`, `then`, `else` |
| `for` | `item`, `flow`, `by`, `args`, `key`, `source`, `children`: `flow` is the name the rows are held by, and `by`, when it is there, the arguments whose values come after it |
| `el` | `tag`, `attrs` (each `{name, parts, bound}`), `on` (each `{event, action, when}`), `model` (`{name, kind, tags}`, or none, `kind` being `Text`, the name of a kind of number, `Date`, `Duration`, or `Bool`, by which the window reads what is typed or ticked, or `Tag`, one of `tags`), `scroll` and `scroll_by`, as `flow` and `by` of a `for`, `form`, `live`, `resets` (each `{name, init}`), `children` |
| `given` | `owns` (each `{name, init}`), `children`: a component's own values, which the window keeps for it |
| `widget` | `name`, `address`, `props` (each `{name, expr}`), `on` (each `{event, params, action}`), `attrs` |

An action is `{k: "back"}`; `{k: "assign", name, expr}`; or `{k, name, args, in}`, `k` `call` or `go`. An expression is
a record whose `k` is its kind, as the parser reads it:

| `k` | Fields |
| --- | --- |
| `int`, `text`, `bool` | `n`, `s`, `v` |
| `number` | `n`: a value written in the program that is no `Int`, a number of another kind, a `Duration`, as `10.min` is, or the `Time` of `Time.epoch` |
| `money` | `cents`, `cur` |
| `interp` | `parts`, as a text's |
| `name` | `n` |
| `pending`, `refusal` | `name` |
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
| `field` | `a`, `name`: a field of a record, or, in digits, the place of a tuple, `0` |
| `index` | `a`, `i` |
| `some` | `value` |
| `is` | `a`, `pat`, `name` |
| `fold` | `list`, `init`, `acc`, `item`, `body` |
| `map` | `list`, `item`, `body`, `agg`, `init`, `by`, `where` |
| `call` | `name`, `args` |
| `method` | `recv`, `name`, `args` |
| `if` | `cond`, `then`, `else` |
| `currency` | `a`, `cur` |

## The person of a device

`/account` is the page of the person of a device. Each `POST` under it comes from the server's own origin, and answers
JSON:

| Path | Body | Answer |
| --- | --- | --- |
| `/account/link` | | `{code, minutes}`: a code of ten characters, `ABCDE-FGHJK`, of the 32 that are not mistaken for others, that makes another device this person, for five minutes, once; 409 for a device with no person yet |
| `/account/join` | `{code}` | The cookie of the code's person; 404 for no such code, 429 after too many wrong ones |
| `/account/devices` | | `{devices}`: each device of the person, this one first, and when it was last seen |
| `/account/others` | `{device}` | `{gone}`: the devices signed out, the one named, or every other one |

## The operator

`POST /operator` carries one value, at most 1 MiB. It is taken from this machine with the token of the log's lock in
`x-skelpy-operator`, or from anywhere with a stamp that signs it; anything else is answered 403.

| Value | What | Answer |
| --- | --- | --- |
| `{effect, args, in, stamp}` | A call of an effect as the operator, in an organisation when `in` says one | `{ok, failure, reject, result, erasing}`: `result` as text; `erasing`, after a `forget`, the services that have not yet deleted the person |
| `{read, args, stamp}` | A read of an agent: `state`, `events`, `logs`, `windows`, or `why`, with texts for its arguments | `{ok, value}` |
| `{op: "operator-link"}` | A code that makes a window the operator, from this machine only | `{ok, code, minutes}` |
| `{op: "operator-unlink"}` | Every window that is the operator made a stranger, from this machine only | `{ok, gone}` |
| `{op: "copy", dest}` | The log copied to `dest`, from this machine only | `{ok, bytes, path}` |

A stamp is `{key, nonce, time, signature}`: the id of an active key of `sky.operator.json`; a word used once; the time
in milliseconds since 1970, within five minutes of the server's clock and not before it started; and the HMAC-SHA-256,
as hex, keyed with the key's secret, of the effect, or the read, a `.`, the SHA-256, as hex, of the bytes of the list of
its arguments, a `.`, the time, a `.`, the word, and, with `in`, a `.` and the hex of the organisation.

### A new version

A server that holds a log answers, on loopback and a port of its own, the version that takes its place, which says the
token of the lock in `x-skelpy-operator`: `POST /let-go`, once the calls running have ended and the log is on disk,
closes the log; `POST /resume` opens it again, for the old one to go on; `POST /done` hands it what it held, closes the
windows so they connect to the new one, and ends it. The lock says this port as `control`.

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
| 503 | `{ok: false, failure}`, with `retry-after: 1` | It may be sent again later, by the same key |

On a node of a cluster, a message whose effect's domain another node holds is sent on to that node with its key, and taken there once for it, whichever node it reached; when that node does not answer, the answer is 503, and the message is sent again later. A gate has the same identity on every node and in every log, as the clock and the operator have.

## A cluster

The nodes of a cluster are listed in `SKELPY_NODES`, `a=https://one.example:8080,b=https://two.example:8080`, each a
name and an address, and each node is told its name in `SKELPY_NODE` and the cluster's key, at least 32 characters, in
`SKELPY_CLUSTER_KEY`. A request of one node to another is a `POST` whose body
is one value, at most 256 MiB, with:

| Header | What |
| --- | --- |
| `x-skelpy-node` | The node that sends it, which is in the list and is not the one it is sent to |
| `x-skelpy-time` | Its time, in milliseconds since 1970, within five minutes of the other's |
| `x-skelpy-word` | 32 small hex digits used once |
| `x-skelpy-signature` | The HMAC-SHA-256, as hex, keyed with the cluster's key, of the node's name, a byte 0, the path, a byte 0, the time, a byte 0, the word, a byte 0, and the body in base64 |

Anything else is answered 403, with nothing said of why.

| Path | Value | Answer |
| --- | --- | --- |
| `/cluster/accept` | `{group, job}`: a message handed to the node of its effect's domain, as a checkpoint keeps it ([the log](log.md)) | `done`, `duplicate`, `held`, or `retry` |
| `/cluster/copy` | `{since, seq, whole, values, rows}`: what the sender holds, from the commit after `since` or whole; `rows`, each `{name, id, row}` | The number of the commit the copy now holds |
| `/cluster/presence` | The sender's windows that are present, each `{name, id, screen, args, tenant, presence}` | |
| `/cluster/call` | `{effect, caller, args, callId, tenant}`: a call of a domain this node holds, as the person who made it | `{ok, failure, reject, result, seq}` |
| `/cluster/account` | `{key}`: the hash of a device's token | The device's person |
| `/cluster/join` | `{code, address}` | Some person, none, or `busy` |
| `/cluster/devices` | `{id}` | JSON: the person's devices |
| `/cluster/signout` | `{id, keep, only}` | JSON: how many devices were signed out |
| `/cluster/gate` | `{gate, effect, args, key}`: a gate's message another node took, whose effect's domain this node holds | `{ok, failure, reject, result, duplicate}` |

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
| `server_state`, `server_events`, `server_log`, `server_windows` | What a running server holds, read through its operator's route |
| `server_call`, `server_forget` | A call as the operator and a forget, each run once a person says yes through the protocol's request for input |

## Limits

| What | At most |
| --- | --- |
| A frame of a window | 2 MiB |
| A request of the operator | 1 MiB |
| A message through a gate | 2 MiB, and a key of 256 characters |
| A request between nodes | 256 MiB |
| How far two clocks of a cluster may differ, and a stamp of the operator from the server's | 5 minutes |
| An address a window says, and the addresses before it | 2048 characters, and 64 |
