# Conformance

The behaviour of `skelpy`, held from outside its code, so that any build of it can be measured. It held the Rust
build of the [foundation](../docs/design/foundation.md) to what the TypeScript build did, until the Rust build passed
every case and took its place, with 0.6.0 ([foundation roadmap](../docs/foundation-roadmap.md), steps A2, A3, and
B12); it holds every change to it since.

```sh
cargo run --release -p skelpy-conformance -- conformance/cases -- target/release/skelpy
```

What comes before `--` is the cases: a folder, or many, searched for cases. What comes after is the command that is
`skelpy`; a word of it that is a path from where the runner starts is made absolute. CI runs every case on Linux
and Windows, and the release against the command of each of the five systems it builds, on that system.

`--steps check,test` runs of each case only the steps that run those commands, and leaves out a case that has none; a
step it leaves out may make what a later one reads, so a flow that mixes commands is held whole only without it:

```sh
cargo run -p skelpy-conformance -- --steps check conformance/cases -- target/debug/skelpy
```

`--skip` leaves out the cases it names, and a name that is not a case of the folders given is a mistake of the list.

`--write` writes into each case what its runs give where it differs from what the case says: the exit code, the
outputs, and the files a run step names, each in its step, the rest of `case.toml` as it was, and a line whose
placeholders still match what was given too. A new case is written so:
its files and its steps, run once with `--write`, and read before it is kept; what a server, a window, or a request
gives is written by hand.

```sh
cargo run -p skelpy-conformance -- --write conformance/cases/flows/command/move -- target/debug/skelpy
```

## A case

A case is a folder of `cases/`: the files of a program, and `case.toml`, which says what is run and what it gives.
Each case runs in a copy of its folder, made for it and removed after, so a log or a file a step writes is there for
the next step and for no other case.

```toml
about = "check --json gives a mistake with its file, line, column, and reason, and exits 1"

[[step]]
run = ["check", "app.sky", "--json"]
exit = 1
stdout_json = '{"ok": false, "errors": [{"file": "app.sky", "line": 5, "col": 10, "reason": "cannot + Int and Text", "kind": "wrong-kind"}]}'
```

A step is one run of `skelpy` that ends, `run`; a window of the server, `window`, opened as a new person's, with the
cookie the page gives, which then sends a frame, `send`, with the frame as the text of its value
([the bytes of a value](../docs/spec/values.md)), or is sent frames, `receive`, each said in `frames` as the text of
its value, and `closed` the code the server closes its socket with, or drains, `send` or `receive` with `drain = true`, what it is sent until it is sent none for half a second, after the
answer to what it sent, set aside unread, as what the other nodes of a cluster say comes at no time a case can say; or is closed, `close`, as a tab is, its person
staying for the window opened again; a server, `serve`, which says its address on its first lines and
runs until the case ends, its `stdout` being what it said up to its address; or a request to that server, `http`,
with its `method`, `path`, `headers`, in which `{{base}}` is the server's address, as a window's origin is, and `body`, whose answer is said by its `status`, `body` or `body_json`, and
`headers`, each a header compared, the others not; or a log of the folder in the form of the store, `log`, read by
the runner as [its specification](../docs/spec/log.md#the-store) says and by nothing of the build's, whose `stdout` is
then its root, each frame after it with each person's value opened with their key, the checkpoints, and the keys, a
line each: a frame that does not sum, is out of its place, or keeps a person's value as it is, a
record of the log whose fields are not in the order of their names, or a key or a checkpoint that does not read, is
said, so a log the build writes is held to the bytes another build reads. A run has:

- `run`, the arguments; `env`, variables of its environment, as the secret of a gate, which a server is given too;
  `cwd`, the folder of the case it runs in, as a command run in a program's folder is; `stdin`,
  what it is given to read;
- `exit`, its exit code, 0 when not said;
- `stdout` or `stdout_json`, and `stderr`, what it writes; a stream a step does not name must be empty, so a case says
  all that comes out;
- `files`, files of the folder after it, with what each holds; `absent`, files that must not be there;
- `timeout`, in seconds, 60 when not said;
- `keep`, what the steps after it use of what it gave, each by a name and the kind of placeholder it is,
  `keep = { link = "code" }`: the first such text of its output, its body, or its frames, which a step after it writes
  `{{link}}` in its arguments, its request, or its frame.

A server has `serve`, its arguments, with `env`, `cwd`, `timeout`, and `stdout`, anything when not said; a request
its `status`, `body` or `body_json`, and `headers`; a window that sends or is sent frames its `frames`, `closed`, or
`drain`; each of them `keep`, and a server, a request, and a window `server`; a log only `stdout`. A step that says a field its kind does not
read, or drains and says frames, is refused, so a case says nothing the runner does not check.

A case may start several servers, each named by `server` on its `serve` step and on the `http` and `window` steps
that go to it, `main` when not said; `{{base:b}}` is the address of server `b`, and `{{free:b}}` a port of the machine
that nothing listens on, the same for each place that names it, as the address of a node a case starts later.

A request may say the `window` whose person sends it, with their cookie; an answer that sets another cookie, as a
device that joins a person, gives it to them.

A text may hold placeholders where a value differs from run to run: `{{id}}`, `{{int}}`, `{{time}}`, `{{short}}`,
`{{port}}`, `{{commit}}` for the commit a command was built at, or `source`, `{{hash}}` for the hash a server gives a page or a program, `{{stamp}}` for the hash of a file's bytes as its address holds it, `{{token}}` for a token a server makes, `{{code}}` for a code that links a device or the operator, `{{text}}` for the rest of a line, `{{any}}` for anything across lines, and `{{dir}}` for the folder the
case runs in. A placeholder may be named, `{{id:order}}`, and each place that names it then holds the same value. In
JSON, a text holds them, a named one the same value in every text that names it, the folder is `{{dir}}` in a text
however JSON escapes it, and objects are compared whatever the order of their keys. Lines end in `\n` on every
system. A command runs with `NO_COLOR=1` and `TZ=UTC`, and without the `SKELPY_` variables of whoever runs it.

The cases run at once, as many as the machine has cores. Only a difference is said, with the case, the step, and the
first line, or the path in the JSON, where it is; the last line counts the cases and those that failed.

A text that holds the two braces `{{` writes them `{{open}}`.

## The databases

`databases/` holds the cases that reach a database server, which CI runs in the jobs that start one, against both
builds: `postgres/`, with the tables `databases/postgres.sql` makes, against the PostgreSQL of the job, at
`postgres://postgres:skelpy@127.0.0.1:5432/postgres`, and `mysql/`, with the tables of `databases/mysql.sql`, against
its MySQL, at `mysql://root:skelpy@127.0.0.1:3306/skelpy`. Each step says the address in its `env`, so the variables of
whoever runs it are not read. The cases of TLS, `postgres/tls` and `mysql/tls`, ask the server for each mode of TLS:
it holds the certificate for `db.skelpy.test` that `databases/certs.sh` writes to `/tmp/skelpy-tls`, of an authority
made for the tests, and `/etc/hosts` gives that name `127.0.0.1`; CI does both before the cases run. Here:

```sh
psql "postgres://postgres:skelpy@127.0.0.1:5432/postgres" -f conformance/databases/postgres.sql
sh conformance/databases/certs.sh /tmp/skelpy-tls   # and the server's ssl_cert_file and ssl_key_file set to it
echo "127.0.0.1 db.skelpy.test" | sudo tee -a /etc/hosts
cargo run -p skelpy-conformance -- conformance/databases/postgres -- target/debug/skelpy
```

## The specifications

`spec/` holds what a specification of `docs/spec/` says by example: `values.json`, the bytes of values of every kind
with their text, and bytes that are not a value; `seeds.json`, the first numbers and identities of some seeds of the
simulation ([the generator of a seed](../docs/spec/seed.md)), which the runner makes with a generator of its own. The runner reads them with a reader of its own, written from the
specification, and the tests of the build read them with its codec (`crates/skelpy-core/tests/bytes.rs`), so the two
agree with the specification and with each other.

The other records were written by the TypeScript build, and each held the Rust build to it while it was ported; now the
test of the Rust build that holds it makes it whole, from the programs of the cases as they are, and says the first
line that differs from it, and the same test run with `SKELPY_WRITE=1` writes it again, so a case added to the suite
is in the records at once:

```sh
SKELPY_WRITE=1 cargo test -p skelpy-core --test syntax
SKELPY_WRITE=1 cargo test -p skelpy-runtime --test eval --test schema --test world --test logs --test cluster
```

`syntax.jsonl` is what the parser reads in each file of the programs of the cases, in the order of their paths, and in
the texts the grammar writes at random (`grammar/src/sample.rs`): the
items of each, by their kind, their name, their place, and the expressions that stand alone written back and written as
the JSON a log hashed the steps of a migration with, by the hash of it, or its mistake, with its place, its help, and
how many mistakes it is; `crates/skelpy-core/tests/syntax.rs`. `eval.jsonl` is what the evaluator gives of each program
of the cases that compiles: the value each shared starts with, and each pure called ten times, as a server calls it,
with the shared state, on arguments made from the kinds of its parameters, the first call on the first of each kind's
values and the second on the last, so zero, the empty ones, the ends of 64 bits, and the longest text are reached, and
the rest at random from a seed of the program's file: each value as its bytes in hex, or one of more than 4096 as how
many they are and the start of their hash, and a call that stops as what it says. `flows/eval/library` is a program of
every expression the evaluator knows, for the record to call; `crates/skelpy-runtime/tests/eval.rs`. `logs.jsonl` is what is read of each log of the cases and of `spec/logs/`: the
form it is kept in, its bytes as the journal reads them, its frames, each person's value opened with the keys beside
it, its events written back and read under other names, what they wrote of each name, the messages and the jobs that
wait after them, its checkpoints read and written back, and its keys, each by its SHA-256;
`crates/skelpy-runtime/tests/logs.rs`. `spec/logs/` holds logs the cases do not, which the first build made and which
are kept as made: `pages.log`, in SQLite, whose frames run from a few bytes to many pages, so its tables have pages of
pages and rows over pages of their own; `wal.log`, whose commits are still in its write-ahead log, `wal.log-wal`, as a
server that stopped without closing it leaves it; and `messages.log`, in the file, whose events send messages of every
kind, take them, stop jobs, and send one again with other arguments. `schema.jsonl` is what a log holds of each record
of each program of the cases that compiles: its version, the hash of its migrations as a log writes it, the hash a log
written before 0.4 holds, the hash under the names the program's renames had, and its fields, by which a log is opened
by a program or refused; `crates/skelpy-runtime/tests/schema.rs`. `world.jsonl` is what the runtime does with each
program of the cases that compiles: a world of a seed with two windows, `anna`'s and `bruno`'s, asked what a server
asks of it when its windows send their frames, forty times, each step drawn from the seed: a call of an effect with
arguments made from the kinds of its parameters, and an id that is sometimes one sent before, held as a window's call
is until its answer is sent; the clock moved; a screen opened with arguments of its kinds; `back`; a value a window
keeps set; a flow scrolled; a window hidden and woken; and one connected again from a place in the log, as after its
connection dropped. Each step says what it answered and the frames each window was sent after it, and the last line of
a program its state and the events of its log; a value of 64 bytes or fewer as its bytes, and a longer one as its
length and the start of its SHA-256; `crates/skelpy-runtime/tests/world.rs`, where `SKELPY_WORLD=<part of a file>`
replays the record of the programs it names, step by step, with the first that differs shown whole. `cluster.jsonl` is
what `skelpy test --simulate --nodes` does with each test of the programs of the cases that compile and can be placed
on many nodes, on two and on three nodes with the seeds 1, 2, and 3: each line one run, what broke it or null, how many
steps the network took, and the start of the SHA-256 of the steps; `crates/skelpy-runtime/tests/cluster.rs`, where
`SKELPY_CLUSTER=<part of a file>` prints the steps of the runs of the programs it names.

[The grammar](../docs/spec/grammar.md) is held by the files of the cases themselves: `grammar/tests/grammar.rs` reads every
`.sky`, `.skyview`, and icon of them with the grammar, and with the parser, and they agree on each, but where the
parser refuses by a rule the grammar lists as one it does not hold. `cargo run -p skelpy-grammar -- verdicts` says, for each,
its rule and whether the grammar takes it, for another reader of the published grammars to agree with: CI gives it to
Lark, `grammar/lark_reads.py`, which reads each file with the published Lark grammar, and to llama.cpp's
`test-gbnf-validator`, `grammar/llama_reads.py`, which reads each with the published GBNF of its kind; both read from
the smallest and say how long each took, with `grammar/reads.py`.

[The log](../docs/spec/log.md) is held by the logs of `flows/logs`, which the TypeScript build wrote in each of its
forms and formats: the first build's tests read them with a reader of their own, written from the specification, the
sums, the root, the events, the tables, the checkpoint, and the keys that open a person's values; the flows read them
with the build, and `spec/logs.jsonl` records what each reads as.

## The compiled code

`compiled/` holds [the compiled code of Skelpy Front](../docs/design/compiled.md#the-expressions) to the evaluator.
`skelpy-compiled` (`compiled/src/`) compiles the pures of the programs of `spec/eval.jsonl`, of `compiled/edges.sky`,
and of programs it makes at random from a seed (`compiled/src/random.rs`), asks the evaluator what each call gives as
it runs, and writes a folder: the modules, what they compute with, `same.js`, which makes the calls, and the calls.
`scripts/compiled.ts` runs it, makes the calls in Node and in a browser, and in between makes each mistake of
`compiled/mistakes.js` in a copy, which a call must say:

```sh
cargo build --release -p skelpy-compiled
node scripts/compiled.ts
```

A call gives the bytes the evaluator gives, having counted no fewer steps, or is left to the evaluator; anything else
fails. An operation added to the list of what is compiled is added to `compiled/edges.sky` as a pure, with the values
where JavaScript and the evaluator could part in `compiled/src/edges.rs` when they are not there yet, and with a
mistake in `compiled/mistakes.js` for each rule it keeps. A pure of `edges.sky` whose name starts with `engine_` is one
the compiler must refuse, and every other one must be compiled: the tool fails otherwise. `skelpy-compiled <folder>
conformance <seed>...` makes its programs at random from other seeds, each in hexadecimal.

The same script holds [the engine](../docs/design/compiled.md#the-engine-as-a-reserve), the module of WebAssembly a
page asks what its code does not compute, to the same evaluator. `compiled/src/asked.rs` writes each pure of the same
programs, compiled or not, as an expression a screen would ask the engine, with what the evaluator gives of each call,
the words of one that stops, and the steps it counts; `compiled/asked.js` asks the engine each, and it must answer the
same bytes or the same words, in the same steps, since it leaves no call to another. Each mistake of
`compiled/engine-mistakes.js` is made in a copy of what asks the engine of a page, and a call must say it. A thing the
engine is to do for a page that no pure shows, as what an attribute holds or whether a call is on its way, is an
expression of `page` in `asked.rs`.

## The compiled screens

`scripts/screens.ts` holds [the compiled screens of Skelpy Front](../docs/design/compiled.md#the-screens) to the
window of today, in a browser:

```sh
cargo build --release -p skelpy -p skelpy-compiled
BROWSER=chromium node scripts/screens.ts
```

It builds eight programs of `examples/` and `projects/` and `compiled/page/`, serves each with `skelpy dev`, and has a
person do things in the window of today. After each thing, a window of today that just opened at the same place must
show the page the compiled screen shows when it is given the frames that window was sent: drawn whole, kept from the
thing before, and drawn from the sources with each screen a module apart, as `skelpy-compiled screens <program>
<folder> <sources>` writes them. With a thing may go what a hand does then that asks nothing of a server, a button
pressed or a text typed: it is done in both pages, which must be the same again.

- `compiled/page/` is a program whose screens come to each rule of a compiled screen that the programs of the
  repository do not come to: a row that reads what is outside it, a side inside a row, a heading that comes alone, a
  link inside a drawing, a text with an ampersand, a component that keeps a value of its own. A rule added to the
  compiler of a screen is added there as something a page shows, with a thing its person does that changes it.
- `compiled/page/Asked.skyview` asks [the engine](../docs/design/compiled.md#the-engine-as-a-reserve) in each place an
  expression may be, what the compiler does not take and sums on each side of 2^53. What a page draws before the engine
  came is not compared: the script waits for it, as `w.comes` says, and then reads the page.
- `compiled/window.js` is what a window holds that a page drawn from values does not show, each thing a sentence
  and a function that throws when it is not held.
- `compiled/mistakes.js` keeps under `drawn` a mistake for each rule of what a screen is drawn with
  (`crates/skelpy-front/js/front.js`): its text in the source, found there once, and what takes its place. The script
  makes each in the copy a page reads, and fails unless a page or the window says it.

The screens the compiler does not take yet are named in the script, with the programs they are of: it fails when the
compiler leaves another, or takes one of them, until the list is changed with it.

The linker writes a short name in place of each name of a module's own ([what a page
downloads](../docs/design/compiled.md#what-a-page-downloads)), by where a word stands, so a name of the browser it
took for one of the module's would be a name nothing holds. The script gives each module written for a browser, those
`skelpy build` wrote and, on a built server, the module of the page as it is sent, to TypeScript
(`scripts/lib/names.ts`), which reads them as a browser does and says each name it cannot find: none may be said.

With `SKELPY_SERVES=built` the programs are served by the servers the build made, whose page is the compiled one where
every screen of the program is compiled: the page such a server draws through [its
connection](#the-compiled-connection) is then what must be the page a compiled screen is when it is given the same
values. The things of `compiled/window.js` and the mistakes ask nothing of a server, and are done on `skelpy dev` alone.

## The compiled session

`scripts/sessions.ts` holds [the session of a compiled page](../docs/design/compiled.md#the-session)
(`crates/skelpy-front/js/session.js`) to the client's (`crates/skelpy-client/src/session.rs`), in Node and in a
browser:

```sh
cargo build --release -p skelpy-compiled
BROWSER=chromium node scripts/sessions.ts
```

`skelpy-compiled sessions <folder> <repository> <seed>` (`compiled/src/sessions.rs`) has the client's session do things
and be sent messages, and writes each step with what the session wrote and held after it: the bytes it sent, what it
said happened, one number of all the values it holds, where the window of each flow is, which calls wait, and whether
it is off its network. `compiled/sessions.js` does each step again with the session of a compiled page, which is to
write the same bytes and hold the same after every one. What is done again is of four kinds:

- **Windows no server is part of**, made from the seed and the same each time: a screen of the tool's own, things its
  person does, and between them each kind of message a server may send, said of what the window holds at that moment
  (`Doing::scene`): the answer of a call it made, a patch that answers what it set, the rows of the flow it moved, its
  screen whole when it asked for it and when it did not, a presence it holds, rows by what changed of them, a map or a
  set by what changed of it, a message of no kind, a message cut short, a value as long as a window may set, a frame
  that says nothing of what is open, of its person forgotten, or of what changed. Some start with what the page before
  them had set, and one opens at no address.
- **Windows of ten programs** of `examples/` and `projects/`, three of each on a server of the tool's own, doing things
  drawn with the seed; and each of them four times otherwise, its messages dropped, said twice, cut short, and said
  late, its connection lost and opened again, its tab hidden. What a server answers is not the same each time, so these
  find a difference and are not what a mistake is told by. A window as its server sent it is done again as the page
  of its program would: given what reads the rows of a flow after what changed of them, and what reads a map or a
  set, each only if the program shows one (`Program::shows_rows`, `Program::shows_a_table`), as
  [the module of its page](../docs/design/compiled.md#what-a-page-downloads) holds each only then. A server that
  sent such a change to the window of another program would leave the two apart.
- **Deltas**, each with the rows, the map, or the set it leaves the client: the delta a server says of one list made of
  another, that delta of other rows and of what is no rows at all, and deltas no server says, of keys that are not held,
  of places past the rows, of lists long enough to be taken row by row. A delta is also given to who has nothing to read
  one of its kind with, rows or a map or a set, whom it must leave nothing. And deltas one after the other, each taken
  into the rows the one before left, as a window takes them: a page keeps what it finds the rows of a long list by from
  one delta to the next, so a delta is to leave after others what the client leaves, and the same when it is taken a
  second time into the same rows. One check counts the rows a delta of one row reads of those it leaves as they are,
  which is none.
- **Pairs of values**, with whether the two are the same value to the client, and **lengths of texts**, with whether a
  window may keep a text that long.

Between Node and the browser the script makes each mistake of `compiled/session-mistakes.js` in a copy of the session,
and a window no server is part of, a delta, a pair, or a length must say it. Each is made in a process of its own
(`compiled/session-mistaken.js`): a mistake can leave a session going round for ever, or holding more with each round,
and that process is ended and the mistake said, where the script itself could not say anything.

The session of a page says in each `hello` that it has the modules of its screens, and the client's says it when it is
told so, so the tool tells every session it makes that it has them (`of_a_page`): the bytes of a `hello` are then the
same, and the servers of the ten programs send their windows no nodes, as they send a page.

A rule added to the session is added to `Doing::scene` as a message that comes to it, with a mistake in
`compiled/session-mistakes.js` for it. `SKELPY_SEED`, eight digits of hexadecimal, makes the windows of another seed.

One thing is not held. A message whose bytes are no value is refused by the client, and the session of a page is held
to that only where the message is cut short: its reader checks that it reads nothing outside the message, and not that
a server wrote each value in its one form, the names of a record in their order. Each such check is bytes every page
would download to refuse what the server that served the page never sends.

## The compiled connection

`scripts/connection.ts` holds [the connection of a compiled page](../docs/design/compiled.md#the-connection)
(`crates/skelpy-front/js/connect.js`), what stands between the session and a browser: its socket, the history, and what
a page keeps for the one loaded after it.

```sh
cargo build --release -p skelpy -p skelpy-compiled
BROWSER=chromium node scripts/connection.ts
```

It builds `scripts/fixtures/connection/`, a program of three screens written for it, runs servers `skelpy build` made
of it, each on a log of its own, and opens pages of them. Two things of a page pass through the script:

- **Its modules.** The module of the page is the sources of the repository, each a module apart, so a mistake is made
  in `connect.js` alone; a module can be kept from coming, or made to come late.
- **Its socket.** The script stands between the page and the server. It can hold a message back, say one no server
  says, cut the connection, refuse the next ones, and read what the window said.

The clock of a page can be stopped and moved, so a wait of five seconds is checked at once. Each thing the script
holds is a sentence, and a function that throws when a page does not show it or a server was not told it: the waits
of a socket opened again, which says the version of its page as the first did, the hello after a server was lost,
each way through the history, a page loaded again with what it had set, a call too long for a server, sentences that
do not come, a module that does not come, a socket told things before the module of the page ran, the rows of a flow
and a set of the state each sent as what changed of it.

The thing that holds each message to its order is to find that one screen was not drawn before another, and it
does not wait a time for that: the page counts the messages it takes of its sockets, so the script knows it has
taken each it was given (`taken`), and a module the page waits for is given to the page again, which is done after
what asked for it before (`has`). So its mistake is said however slow the browser is that day. The other things
that find that something did not happen wait a fixed time for it, 60 to 200 ms, and each says its mistakes at a
fifth of that time in Chromium.

Then each mistake of `compiled/connection-mistakes.js` is made in the copy of `connect.js` a page reads, and a thing
must say it: its text in the source, found there once, what takes its place, and the thing that says it. The mistakes
are made four at a time, each with pages of its own on a server of its own, and each thing waits less for what a
mistake keeps from coming than for what is to come. A mistake that no thing says fails the script.

Before the mistakes, each thing is done again on the page as a server sends it, on a server of its own: the module
of the page joined by the linker, with each name of its own written short, and the module of each screen as it is
sent. So what the linker writes is held to do what the sources do, thing by thing.

A rule added to the connection is added as a thing, with a mistake in `compiled/connection-mistakes.js` for it. A rule
no thing can come to is not a rule: it is removed, or the script is given the message that comes to it.

`node scripts/browsers.ts` runs it with every other browser script. Each of those that starts the server of a program
runs twice: on `skelpy dev`, whose page is the window of today, and on the server `skelpy build` makes of the program
(`SKELPY_SERVES=built`), whose page is the compiled one where every screen of the program is compiled. So what a script
holds of a program, the `browser.ts` of each project among them, is held of both windows.

## Harvested cases

`cases/harvest/` was made, not written: each program the tests of the TypeScript build loaded, with every file the
loading read, is a case, named by a hash of its files, so the harvest did not depend on which test loaded it or in
which order the tests ran, and what it expects is what the TypeScript
command said of it: `check --json`, and for a program that compiles, `map`, `surface`, `processing`, `place`, and
`test` when it has tests. The command was the oracle, so a case holds what `skelpy` does, whatever a test of the
inside expected. A program whose files named a folder or a server of the machine the tests ran on was left out, since
it is another program on another machine.

The harvest was made again with each change of the TypeScript build until the records of `spec/` moved to the Rust
build (step B12), whose tests no longer load programs of the first build's tests; the harvested cases are kept as they
were last made, and a change of the language that changes what one of them gives writes it again with the runner's
`--write`, in the same commit, as any case.

## Flows

`cases/flows/` holds what a person does with the command, step by step: each folder has a program, the files it
needs, and its `case.toml`, in which what differs from run to run, an `Id`, a time, is written as its placeholder. A flow
is written as any case is, its runs with `--write` and what a server or a window gives by hand. A flow may say `from`, a
folder of the repository, an example or a project, which is copied into it first, so the case runs on the program as the
repository has it.
The flows are the command's help and `explain`; `agents`, `check --fix`, which mends a slip and a mistake of syntax and moves screens of nodes to views, `move`, `call`, `operator`, the packages,
`test --simulate`, and `mcp`; a server's routes, its windows, which send frames and are sent them, each said as the
text of its value, its account with a device linked by its code and signed out, its gates with signed messages, the
operator's commands that reach it, a new server that takes its place, and two nodes of a cluster; each example and project, with what every
tool says of it; and the logs below.

`cases/flows/logs/` holds logs the TypeScript build wrote, in SQLite, in the file of 0.3, and with a checkpoint,
with the keys of their people, and logs of each format before today's, `format-1-0.1`, `format-1`, `format-2`, and
`format-3`, which 0.1.0, 0.2.0, the build of `main` that wrote format 2, and 0.3.0 wrote, each checked out beside the
repository and run with `old-log.ts`; they are read with the program as it is written today. Each is kept as it was
written, so every build after it is measured on whether it opens them: `why`, `person`, `check --log`, `call`,
`forget`, `copy`, and `restore` on each. `logs.ts` wrote them once, or the ones it is named; it is not run again in
CI, since a new log would be another one. Where the two runs of a flow gave the same `Id`, or the same time before
the day they ran, the case holds it as it is, since it is a log's or a program's; any other piece that may differ is
its placeholder. Each ends with a step `log`, which reads the store the command took the old log over into, by the
runner's own reader; and `store` holds a log the command writes itself, through its server, with two people's values,
one kept for a time, and one person forgotten, read the same way.

## What each test of the TypeScript build holds

Every file of the first build's `test/` was read for what it holds (step A3), and each left with it at the switch,
held as this table says. What a person or another system meets, what the command
prints, what a server answers and sends, what a log holds, is a case above. What a test reaches through the inside
of the TypeScript code, `World` and its calls, the checker's types, the client's functions, is a behaviour too, but
one no case can reach from outside without a door the language does not have; it is held by porting the test with
the code it tests, to the same assertions in Rust, at the step of the [foundation roadmap](../docs/foundation-roadmap.md)
that ports that code, whose *Done when* waits on it. A program each test loads is a harvested case either way.

| File | Held by cases | Ported with |
| --- | --- | --- |
| `access` | harvest: what the compiler refuses of a click or a tabindex | B9, the contrast the window works out |
| `account` | flows: a device linked by its code, its devices, signed out | B8, the routes' edges |
| `address` | harvest, flows: a screen with an argument, back, a refused screen | B6 and B8, addresses read back |
| `aggregate` | harvest; `spec/eval.jsonl` | B4, the values of a mean and of a map, in `crates/skelpy-core/src/eval/machine.rs`; B6, the totals as they move |
| `ai` | flows: `mcp`, `map`, `check --json` | B10, the tools' inside |
| `alignment`, `docs` | none: they hold the repository's documents | B12: the programs of the documents, by `crates/skelpy/tests/documents.rs`; what the documents say of the repository, into the workspace at the switch |
| `boundary` | flows: refused routes, frames, and addresses | B6 and B8, the limits of a call and a window |
| `build` | none yet: `build` writes servers for each system | B10, with a case of the built server |
| `cli` | flows: the command, its help, and its mistakes | B10 |
| `client` | none: the client's functions | B9 |
| `cluster` | flows: two nodes, a call of a value the other holds; `spec/cluster.jsonl` | B6, the simulated network |
| `databases` | `databases/`: the statements of `check --db`, and TLS in each mode, against PostgreSQL and MySQL in their jobs of CI; `flows/command/checkdb`, against SQLite | B7: `crates/skelpy-runtime/tests/sqlite.rs`, a file of SQLite reached by a world, and `postgres.rs` and `mysql.rs`, the clients against the servers of the jobs, each mode of TLS with them |
| `diagnostics`, `errors`, `names`, `types`, `kinds`, `fields`, `moved`, `wire`, `widget` | harvest: what `check` says of each program; flows: `explain`, `check --fix` | B3, the checker's inside |
| `durability`, `keys`, `store`, `person` | flows: logs of every store, a checkpoint, forget, copy, restore | B5 |
| `for`, `lookup`, `owned`, `reads`, `relation`, `shapes`, `tenant`, `total`, `purpose` | harvest | B6, what a call does and what a window is sent |
| `grammar` | the files of every program of the cases; `spec/syntax.jsonl` | B2: `crates/skelpy-core/tests/syntax.rs`, with the parser against the grammar by the texts it writes, and what is on a line |
| `log` | the logs of `flows/logs`, read as `docs/spec/log.md` says | B5 |
| `measure` | none: the measure of agents, a tool of the repository | B12: `measure/test.ts` and `measure/checks/tests/`, with the measure on Node and its checks of Skelpy in Rust |
| `modules`, `packages` | harvest; flows: `move`, `graph`, the packages | B3 and B10 |
| `order` | none: the windows of `spec/world.jsonl` sort their flows in it | B6, the order of a flow's rows, in `crates/skelpy-core/src/value/order.rs` |
| `operate`, `security` | flows: `mcp`, gates, refused calls, `security` | B8 and B10 |
| `outside` | harvest; the stand-ins at `memory://` in `spec/world.jsonl` | B7: the stand-ins by the record, and the clients over HTTP, with a world whose service answers from this machine, by `crates/skelpy-runtime/tests/http.rs` |
| `protocols` | `docs/spec/protocols.md`, against the routes, the frames, and the tools; flows: windows, the operator, gates, a cluster, `mcp` | B8, B9, and B10, each with its side |
| `recap` | harvest; flows where a fix is a command's | each with its area |
| `simulate` | flows: `test --simulate`, `--seed`; `spec/seeds.json` | B6 |
| `skelpy` | harvest; flows: windows, calls, the operator; `spec/eval.jsonl` | B4, a preview and a row read by its key, in `crates/skelpy-core/src/eval/`; B6 |
| `surface` | harvest; flows: `surface`, `why` | B10 |
| `update` | flows: `check --log`, a server that takes over | B6 and B8 |
| `values` | `spec/values.json` | B1: `crates/skelpy-core/tests/bytes.rs` |
| `views` | harvest; the checks in a browser | B9 |
| `zones` | none: it says `crates/skelpy-core/data/offsets.txt` lists the zones of the system's calendar and agrees with it | B12: `node scripts/zones.ts --check`, and the tests of `crates/skelpy-core/src/zones.rs` |

The checks in a browser, in `scripts/` and each project, run whichever build `SKELPY_BIN` names, or the one
`cargo build --release -p skelpy` writes: `update.ts` among them, which builds each version of a program
with `skelpy build` and runs it on one log, as a new version takes the place of the running one. Each version
is of a compiled page, which a browser keeps: it holds that a visit again is sent no byte of the page, that a visit
after a new version is sent the new page and loads no other first, that a page of the version before a person goes
back to is loaded again, and that the module of a page of another version loads the page again, once. What a browser
asked for the page and what it was answered the script hears at a port of its own between the two, since a browser
says in its own way whether a page came whole; and each browser has a profile, where it keeps a page from one visit
to the next. That a built server
keeps its log across a restart is checked by the release, on each system (`scripts/release/`).
