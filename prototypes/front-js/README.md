# A prototype: the screens compiled to JavaScript

A test that may be thrown away. It asks one question of the first visit of a Skelpy page, which is 400 KB and 2.4 s on a phone because the page carries the engine of the language ([the screens beside others](../../docs/limits.md#the-screens-beside-others)): what does a page weigh, and how fast is it, when `skelpy build` writes each screen as a small module of JavaScript, as Svelte and Solid write a component, and the engine stays on the server?

Nothing here is part of Skelpy, and nothing outside this folder was changed for it. The numbers are in [RESULTS.md](RESULTS.md).

## What it is

- **`tools/compile.mjs`**, the prototype of the compiler. It reads what `skelpy build` writes of a screen today, its nodes and its pures (`dist/screens/<Screen>.bin`), and writes a module for that screen alone. The fixed parts of the screen are HTML, copied with `cloneNode`. Each part that changes is one line, which says by a bit for each name which names it reads: nothing is tracked while the page runs, and no copy of the page is compared with another. The compiled screens of the three programs are in `out/`, as the tool wrote them.
- **`runtime/front.js`**, what every screen shares (232 lines): the rows of a list kept by their keys, a form that sends one call at a time, the calls on their way and why one was refused, what the window says over its page, the name of the tab, and the focus when the window comes to another place.
- **`runtime/values.js`**, the expressions a compiled screen computes itself. The rule is **identical by construction**: an operation is here only when JavaScript gives, for every value of the kinds it reads, the value the engine gives (whole numbers while they stay within 2^53, texts, true and false, ids, tags, `some`, a field of a record). Given anything else it does not guess: it stops with `Engine`, which says the screen needs the engine for this. The compiler does the same as it builds: an expression that is not on the list is not written, and the screen is said to need the engine, with the reason.
- **`runtime/codec.js`** and **`runtime/connection.js`**, for a page of a Skelpy server: the bytes of a value ([values.md](../../docs/spec/values.md)) and the window protocol ([protocols.md](../../docs/spec/protocols.md)), said by a page that holds no engine.

## The two hosts

A piece of Skelpy is to work alone ([pieces.md](../../docs/design/pieces.md)), so the compiled screens are measured twice.

- **`hosts/port`: Skelpy Front alone.** The page of an application that has its own server, which here is the port of each program for Node.js (`compare/<program>/node`), the one the pages written for React, Vue, and Svelte speak to. The page gives the screen what it shows and is asked what it calls, which is what `given` asks of an application. No Skelpy server runs.
- **`hosts/skelpy`: with Skelpy Back.** The same compiled screens as windows of the program's own Skelpy server, which is not changed: `hosts/skelpy/before.mjs` stands before it, serves the compiled page at its origin, and passes the socket on. With `LEAN=1` it also takes out of the screen a window is sent whole the nodes and the pures, which a compiled page does not read: what a server would leave out itself for such a page.

## To run it

```sh
prototypes/front-js/run.sh build      # Skelpy, the three programs, the pages of the frameworks, the prototype's
prototypes/front-js/run.sh check      # the sides do the same 36 things and must show the same (compare/pages/check.ts)
prototypes/front-js/run.sh measure    # each side measured in Chromium (compare/pages/measure.ts), into results.jsonl
prototypes/front-js/run.sh table      # the tables of results.jsonl
node prototypes/front-js/tools/cover.mjs <built program> <its source folder>...   # what the compiler covers of a screen
prototypes/front-js/conform.sh [chromium] [firefox] [webkit]   # the expressions held to what the evaluator gives
prototypes/front-js/beside.sh         # two screens of examples/, compiled, beside the window of today
```

`conform.sh` holds the compiled expressions to the evaluator twice: by the record of the conformance suite (`conformance/spec/eval.jsonl`), and by calls made for the edges. `tools/edges/edges.sky` is a program of each operation the prototype writes, `tools/edges.mjs` calls each on the values where JavaScript and the evaluator could part (whole numbers around 2^53, a division with each sign and by zero, texts whose order in UTF-16 is not their order in UTF-8, the keys of a set, a range that holds nothing), and `tools/pures` has the evaluator itself write what each call gives. The same calls are made in Node and in a page of each browser named (`tools/conform-run.js`).

`BROWSER` names the browser of `run.sh check` and of `beside.sh`: `chromium`, `firefox`, or `webkit`. The workflow `.github/workflows/prototype-front-js.yml` runs the three of them in each browser, for the branch of the prototype alone.

It needs what `compare/run.sh pages` needs. The sides are `skelpy` (the window of today), `react`, `vue`, `svelte`, `compiled` (the compiled screens alone, on the port), `together` (on the Skelpy server as it is), and `lean` (on a Skelpy server that sends a compiled page no nodes).

## What it does not do

It is a prototype, and each of these is said where the code meets it, never passed over in silence:

- The compiler writes what the 14 screens of `projects/` and `examples/` use, but `preview`, which is the engine's by its nature. What it does not write it counts (`tools/cover.mjs`): a `match`, a block, a record written out, an index, the methods of a list and of a text but `count`, `length`, `map`, `has`, and `contains`, an input bound to a number, a window of the rows of a flow, a text of a language, a component that keeps values of its own, `<svg>`.
- Where an expression needs the engine as the page runs, the prototype throws, and loads no engine: the engine as a reserve, fetched only by a screen that needs it, is the second level of the design and is not built here.
- The values a screen starts with are read from the `local` lines of its file, where a build has them from the program.
- The sentences Skelpy says of its own are in English only.
- The window does not draw a dialog, keep the focus of a row that moves, say it is offline, or do what an effect tells it (`focus`, `scroll`, `download`), which the page of today does in 44 KB of script.
- A measure is of Chromium alone (`compare/pages/measure.ts`): what the compiled screens weigh and cost in Firefox and in WebKit was not measured, only that they show and compute the same there.
