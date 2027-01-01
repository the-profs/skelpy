# What the prototype measured

1 January 2027, on `main` at 665926c, in two steps.

**The first step** measured what a compiled screen weighs and costs: one machine of four cores, Chromium 159, the
middle value of three rounds, the sides measured one after the other in each round (`run.sh measure`), nothing else
running. The programs are the three of `projects/`: booking, teams, courses.

**The second step** closed what the first left open: how much of the screens the compiler writes, and whether what
it writes computes what the engine computes, in each browser. It wrote the parts of the language the 14 screens use
and the first step had not, made calls for the edges and had the evaluator itself answer them, and ran everything in
Chromium, Firefox and WebKit, in a workflow of this branch, three times in Firefox and twice in the two others
(runs [53079483907](https://github.com/the-profs/skelpy/actions/runs/53079483907), which was run again in Firefox,
and [53080955118](https://github.com/the-profs/skelpy/actions/runs/53080955118)).

The sides:

- **Skelpy**: the window of today, its WebAssembly engine with it, and the Skelpy server.
- **React, Vue, Svelte**: the pages of `compare/pages`, served by the Node port of each program.
- **Compiled**: the screens the prototype wrote as JavaScript, in a page of HTML, with the Node port. No part of Skelpy
  runs: this is Front alone.
- **Together**: the same screens with the Skelpy server of today, not changed, spoken to by `runtime/connection.js`.
- **Lean**: as Together, with the two things a compiled screen already holds (`ui` and `pures`) taken out of the first
  frame on its way to the page (`hosts/skelpy/before.mjs` with `LEAN=1`). It stands for a server that leaves them out.
  No server does yet.

## Beside what was set before the prototype

What would confirm the road and what would refute it was written before a line of the prototype
(`/mnt/project-files/ricerca-front/front-leggero-e-veloce.md`).

| What | Confirms | Refutes | Compiled, alone | Together, the server of today | Lean |
| --- | --- | --- | --- | --- | --- |
| A first visit, KB on the network | under 15 | over 25 | **5.67 to 6.25**: confirms | 12.8 to 18.6: two of three over 15, none over 25 | 8.2 to 8.6: confirms |
| A first visit on a phone, ms to the first paint | 640 at most | over 850 | **540 to 552**: confirms | 604 to 648: one of three is 8 over | 576 to 580: confirms |
| A click that stays in the page, µs | 11 at most | over 31 | **2**: confirms | 2: confirms | 2: confirms |
| A change on a small screen, µs of the main thread | 670 at most | over today's | **428 to 456**: confirms | 464 to 478: confirms | 454 to 478: confirms |
| A change in a hundred rows, µs of the main thread | 1,800 at most | over today's | **1,287 to 1,464**: confirms | 1,334 to 1,489: confirms | 1,313 to 1,444: confirms |
| MB of memory more than a tab that shows nothing | 13 at most | over 20 | **11.7 to 12.6**: confirms | 14.9 to 15.1: neither | 13.0 to 13.5: neither, by half a MB |
| The 36 things `compare/pages/check.ts` does | all the same | one differs | all the same in Chromium and WebKit; in Firefox all the same twice, and once 35, where the one is the window of today's (below) | the same | not run in Firefox and WebKit |
| Expressions of the 14 screens written as JavaScript | over 95% | under 80% | **99.2% (124 of 125)**: confirms | the same | the same |
| Calls that give other bytes than the evaluator | none, in three browsers | one the engine cannot take | **none of 20,687, in Chromium, Firefox and WebKit**: confirms | the same | the same |

In one sentence each:

- **Alone, every measure of weight, speed and memory confirms.** A first visit is a seventieth of today's (414 to 420
  KB) and a third of Svelte's (18 to 19 KB). The first paint on a phone is 2.4 s today, 0.60 to 0.61 s with Svelte,
  0.54 to 0.55 s here.
- **With the server of today, not changed, the weight is not confirmed**: the first frame of the socket carries the
  nodes and the pures of the screen again (4.5 to 10.7 KB), which a compiled screen holds already. Taken out (Lean), a
  first visit is 8.2 to 8.6 KB. The 2.2 KB more than alone is the connection: the deltas of a list, the addresses, the
  calls not answered yet.
- **How much is written confirms**: 124 of the 125 expressions of the 14 screens, and 10 screens whole. The one left
  is `preview`, which runs an effect ahead of the server and is the engine's by its nature. A page that needs the
  engine weighs what a page weighs today, about 400 KB, of which 392 KB is the engine.
- **That the results are the same confirms, for what the prototype writes**: of 28,476 calls, 20,687 gave the bytes
  the evaluator gives, 7,789 said they need the engine, none gave other bytes, and each browser ended each call as
  the others did. Of the pures of the conformance suite, which use the whole language, the prototype writes 236 of
  491: the rest are the engine's until they are written.

## What was learned

1. **The weight of today is the engine, and a compiled screen does not need it.** The script of a compiled page is
   4.1 to 4.9 KB on the network alone, 6.4 to 7.0 KB with the connection, beside 13.3 KB of script and 393 KB of
   WebAssembly today.
2. **The window of today is near at each change since 665926c**: 688 to 725 µs on a small screen and 1,563 to 1,627 µs
   in a hundred rows, where the comparison of 31 December read 950 and 3,300 to 3,600. A compiled screen does three
   fifths to two thirds of that work on a small screen and four fifths to nine tenths in a hundred rows. Beside
   Svelte it is 35 to 90 µs less on a small screen, 250 µs less for a row more in a hundred, and at par for a row
   changed; a difference under 150 µs is within what this machine varies by.
3. **A field read shows a personal value.** The server sends a personal field as it is held, and the engine shows its
   value when the field is read (`crates/skelpy-core/src/eval/read.rs`). The first compiled screen did not, and one of
   the 36 things differed until it did. This is the kind of rule two executors can come apart on.
4. **Where the focus goes at an arrival depends on a frame in the window of today, and in Firefox it went
   elsewhere once in three runs.** The server answers a `go` with a screen of no rows and then a patch with the
   row. The window of today draws at the next frame: when it has both by then the focus is on the heading, and when
   it has drawn before the row came the focus is on `main`. That happened in the first of three runs in Firefox
   ("Ada makes Lanterns and is in it", of teams), and in none of the two runs in Chromium and in WebKit. The
   compiled screens put the focus on the heading in every run of the three browsers. It is the one thing of the 36
   that differed in any browser, and it is the window of today that leaves what Skelpy says it does
   (`docs/compare.md`: the focus on the heading of a screen it comes to), by how the frames fall.
5. **Memory follows what the page holds, not the engine alone**: 20 to 22.5 MB today, 11.7 to 12.6 MB compiled and
   alone, under each of the three others (12.9 to 13.6 MB). Together is 15 MB, and Lean is 13.0 to 13.5 MB: the
   difference is the nodes and pures the first frame carries, decoded and never read.
6. **The conformance record alone does not hold the compiled code, and calls made for its edges do.** The record
   calls each pure on zero, on the ends of 64 bits, and at random, which is past 2^53 nearly always: a `*` that no
   longer stops past 2^53 gave the bytes of the record in every call. The calls of `tools/edges.mjs` catch it 329
   times, and six other mistakes made on purpose: a division that rounds down (255), a remainder with the sign of
   the divisor (613), texts in another order (214), a range that keeps its end (489), a key read without its sign
   (2), texts normalised before they are searched (2).
7. **The rule of the same result held where it was pressed.** A text is ordered by its units of UTF-16 in the
   engine as in JavaScript (`docs/spec/values.md`), a division is toward zero in both once it is written as what is
   left over taken away, and JavaScript's zero with a sign, which a product gives, had to be made the zero. None of
   the three was caught by the record, and each is a line of `runtime/values.js` now.

## What the prototype is not

- It is not Front. The page script of today does what `runtime/` does not: a dialog, a focus kept through a paint, a
  window off the network, a `tell`, a text in the language of the reader, an input that answers at each key, an
  input bound to a number, a window of the rows of a flow. Each adds weight, and the numbers above are a floor. The
  estimate of the research (under 15 KB with all of it) is still an estimate. Three of the 14 screens are not
  compiled whole for two of these: an input bound to a number (bistro, rooms), and a window of the rows of a flow
  with its `cancel` (notes).
- The engine is not reached for what the compiler does not write: a screen that needs it does not build here, and a
  call that asks for it as the page runs throws. None did in the 47 things done in a browser.
- What a paint may cost (ten million steps), and a text near 16 MiB, are bounds of the engine the compiled code holds
  only in part: it stops at a text past a third of the bound and at a range of more than a million, and counts no
  steps.
- The compiler is 573 lines of JavaScript that read what `skelpy build` wrote. The starts of a screen's own values are
  read from its source by a pattern, and a sentence is written in English alone.
- Alone, the page needs what tells it the values: 134 lines here for the three programs (`hosts/port/`), beside the
  156 to 176 lines of socket a page of React, Vue or Svelte has in `compare/pages`.
- What the compiled screens weigh and cost was measured in Chromium alone. In Firefox and in WebKit they were held to
  the window of today and to the evaluator, and not measured.
- One visit of the Vue page never told its first paint in the second round (`measure.ts` waited two minutes). The
  side was measured again; the cause was not looked for.

## The numbers

The middle value of three rounds, of the first step. The pages of the three programs were built again after the
second step, and their scripts weigh what they did (3.88, 4.63 and 4.15 KB alone, before the headers of an answer).
A time "until painted" falls on a frame of the browser, so differences under a frame say little; the work of the
main thread is the steady measure.

### booking

| | Skelpy | React | Vue | Svelte | Compiled | Together | Lean |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A first visit: KB the network carried, the first frames of the socket with them | 418 | 62 | 23.4 | 18 | 5.67 | 16.4 | 8.2 |
| of them the page and its styles | 2.88 | 1.31 | 1.3 | 1.3 | 1.32 | 1.32 | 1.32 |
| of them script | 13.3 | 60.5 | 21.9 | 16.5 | 4.14 | 6.35 | 6.35 |
| of them WebAssembly | 393 | 0 | 0 | 0 | 0 | 0 | 0 |
| of them anything else | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| of them the first frames of the socket | 8.74 | 0.211 | 0.211 | 0.211 | 0.211 | 8.74 | 0.529 |
| A first visit: KB of what was asked for, once unpacked | 1,498 | 226 | 62.7 | 47.5 | 11.5 | 18.1 | 18.1 |
| A first visit: ms to the first paint of the screen | 52 | 40 | 40 | 40 | 40 | 40 | 40 |
| A first visit on a phone: ms to the first paint of the screen | 2,452 | 828 | 640 | 604 | 544 | 632 | 576 |
| A visit again: KB the network carried, the first frames of the socket with them | 9.89 | 0.638 | 0.633 | 0.631 | 0.646 | 9.17 | 0.967 |
| A visit again: ms to the first paint of the screen | 52 | 44 | 28 | 40 | 28 | 28 | 28 |
| A visit again on a phone: ms to the first paint of the screen | 500 | 412 | 416 | 408 | 412 | 476 | 412 |
| MB of memory of the tab at its first screen, more than a tab that shows nothing | 22.1 | 13.4 | 13.5 | 13.2 | 12.6 | 14.9 | 13.5 |
| A click that changes only the page: µs until the page changed | 33 | 24 | 13 | 9 | 2 | 2 | 2 |
| a guest books: the seats of a slot, of two: bytes a window is sent | 247 | 119 | 119 | 119 | 119 | 247 | 247 |
| a guest books: the seats of a slot, of two: ms from the click until the middle one of the others painted it | 4.1 | 5.22 | 4.96 | 4.69 | 4.38 | 4.15 | 4.25 |
| a guest books: the seats of a slot, of two: ms from the click until the last of the others painted it | 5.49 | 6.33 | 6.28 | 5.71 | 5.71 | 5.38 | 5.53 |
| a guest books: the seats of a slot, of two: µs of the main thread of a window | 691 | 657 | 587 | 503 | 438 | 478 | 478 |
| a guest cancels: the seats of a slot, of two: bytes a window is sent | 247 | 120 | 120 | 120 | 120 | 247 | 247 |
| a guest cancels: the seats of a slot, of two: ms from the click until the middle one of the others painted it | 4 | 4.88 | 4.76 | 4.32 | 4.11 | 3.96 | 3.97 |
| a guest cancels: the seats of a slot, of two: ms from the click until the last of the others painted it | 5.35 | 6.03 | 5.88 | 5.65 | 5.28 | 5.04 | 5.01 |
| a guest cancels: the seats of a slot, of two: µs of the main thread of a window | 688 | 650 | 576 | 491 | 456 | 470 | 478 |

### teams

| | Skelpy | React | Vue | Svelte | Compiled | Together | Lean |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A first visit: KB the network carried, the first frames of the socket with them | 414 | 62.4 | 25 | 19 | 6.25 | 12.8 | 8.6 |
| of them the page and its styles | 2.67 | 1.25 | 1.26 | 1.25 | 1.27 | 1.28 | 1.28 |
| of them script | 13.3 | 61 | 23.7 | 17.6 | 4.91 | 6.99 | 6.99 |
| of them WebAssembly | 393 | 0 | 0 | 0 | 0 | 0 | 0 |
| of them anything else | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| of them the first frames of the socket | 4.5 | 0.066 | 0.066 | 0.066 | 0.066 | 4.5 | 0.329 |
| A first visit: KB of what was asked for, once unpacked | 1,498 | 227 | 67.5 | 51 | 14 | 20.3 | 20.3 |
| A first visit: ms to the first paint of the screen | 56 | 40 | 40 | 40 | 40 | 40 | 40 |
| A first visit on a phone: ms to the first paint of the screen | 2,416 | 828 | 648 | 612 | 552 | 604 | 580 |
| A visit again: KB the network carried, the first frames of the socket with them | 5.65 | 0.488 | 0.499 | 0.484 | 0.51 | 4.96 | 0.782 |
| A visit again: ms to the first paint of the screen | 52 | 44 | 44 | 28 | 28 | 28 | 28 |
| A visit again on a phone: ms to the first paint of the screen | 464 | 416 | 412 | 408 | 412 | 448 | 412 |
| MB of memory of the tab at its first screen, more than a tab that shows nothing | 20 | 13.6 | 13.5 | 13.3 | 12.5 | 15.1 | 13.1 |
| A screen of a hundred rows: ms from the click until it was painted | 9.5 | 6.9 | 7 | 7.15 | 6.15 | 6.4 | 7.35 |
| A screen of a hundred rows: ms of its main thread | 6.43 | 7.38 | 5.97 | 6.78 | 4.2 | 4.37 | 4.23 |
| a member adds a project: a row more, of a hundred at most: bytes a window is sent | 297 | 120 | 120 | 120 | 120 | 297 | 297 |
| a member adds a project: a row more, of a hundred at most: ms from the click until the middle one of the others painted it | 5.39 | 6.08 | 6.43 | 6.41 | 5.37 | 5.7 | 5.9 |
| a member adds a project: a row more, of a hundred at most: ms from the click until the last of the others painted it | 7.75 | 8.09 | 8.67 | 8.5 | 7.3 | 8.18 | 7.92 |
| a member adds a project: a row more, of a hundred at most: µs of the main thread of a window | 1,563 | 1,482 | 1,480 | 1,534 | 1,287 | 1,334 | 1,313 |
| a member finishes a project: a row changed, of a hundred: bytes a window is sent | 246 | 119 | 119 | 119 | 119 | 246 | 246 |
| a member finishes a project: a row changed, of a hundred: ms from the click until the middle one of the others painted it | 5.46 | 6.94 | 6.22 | 5.91 | 6.47 | 6.69 | 5.89 |
| a member finishes a project: a row changed, of a hundred: ms from the click until the last of the others painted it | 8.7 | 9.63 | 8.76 | 8.89 | 9.14 | 9.24 | 9.03 |
| a member finishes a project: a row changed, of a hundred: µs of the main thread of a window | 1,627 | 1,686 | 1,565 | 1,488 | 1,464 | 1,489 | 1,444 |

### courses

| | Skelpy | React | Vue | Svelte | Compiled | Together | Lean |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A first visit: KB the network carried, the first frames of the socket with them | 420 | 62.2 | 23.6 | 18.3 | 6.11 | 18.6 | 8.52 |
| of them the page and its styles | 2.88 | 1.31 | 1.3 | 1.31 | 1.32 | 1.32 | 1.32 |
| of them script | 13.3 | 60.5 | 21.9 | 16.6 | 4.41 | 6.59 | 6.59 |
| of them WebAssembly | 393 | 0 | 0 | 0 | 0 | 0 | 0 |
| of them anything else | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| of them the first frames of the socket | 10.7 | 0.391 | 0.391 | 0.391 | 0.391 | 10.7 | 0.606 |
| A first visit: KB of what was asked for, once unpacked | 1,498 | 226 | 62.9 | 48 | 13 | 19.5 | 19.5 |
| A first visit: ms to the first paint of the screen | 56 | 40 | 40 | 40 | 40 | 40 | 40 |
| A first visit on a phone: ms to the first paint of the screen | 2,480 | 828 | 644 | 612 | 540 | 648 | 576 |
| A visit again: KB the network carried, the first frames of the socket with them | 11.9 | 0.816 | 0.812 | 0.817 | 0.828 | 11.2 | 1.05 |
| A visit again: ms to the first paint of the screen | 52 | 44 | 44 | 28 | 28 | 28 | 28 |
| A visit again on a phone: ms to the first paint of the screen | 516 | 412 | 416 | 412 | 400 | 488 | 412 |
| MB of memory of the tab at its first screen, more than a tab that shows nothing | 22.5 | 12.9 | 13.6 | 13.5 | 11.7 | 14.9 | 13 |
| a student enrols: the seats left of a course, of two: bytes a window is sent | 244 | 115 | 115 | 115 | 115 | 244 | 244 |
| a student enrols: the seats left of a course, of two: ms from the click until the middle one of the others painted it | 4.67 | 5.64 | 5.8 | 5.7 | 4.6 | 4.57 | 4.97 |
| a student enrols: the seats left of a course, of two: ms from the click until the last of the others painted it | 6.26 | 7.15 | 7.18 | 7.04 | 5.9 | 5.87 | 5.96 |
| a student enrols: the seats left of a course, of two: µs of the main thread of a window | 704 | 632 | 595 | 520 | 431 | 473 | 471 |
| a student withdraws: the seats left of a course, of two: bytes a window is sent | 244 | 116 | 116 | 116 | 116 | 244 | 244 |
| a student withdraws: the seats left of a course, of two: ms from the click until the middle one of the others painted it | 4.82 | 6.06 | 6.01 | 5.49 | 5.17 | 4.71 | 4.79 |
| a student withdraws: the seats left of a course, of two: ms from the click until the last of the others painted it | 5.88 | 7.11 | 7.28 | 6.79 | 6.27 | 5.75 | 5.8 |
| a student withdraws: the seats left of a course, of two: µs of the main thread of a window | 725 | 654 | 594 | 513 | 428 | 464 | 454 |


## What the compiler writes of the 14 screens

`tools/cover.mjs` on the three programs of `projects/` and the seven of `examples/`, after the second step. A part of
the page not drawn is a thing the runtime lacks, not an expression, and needs no engine.

| Screen | Expressions | Written as JavaScript | Need the engine | Parts of the page not drawn | The screen whole |
| --- | ---: | ---: | ---: | ---: | --- |
| booking/Page | 15 | 15 | 0 | 0 | compiled |
| teams/Projects | 13 | 13 | 0 | 0 | compiled |
| teams/Start | 8 | 8 | 0 | 0 | compiled |
| courses/Home | 24 | 24 | 0 | 0 | compiled |
| bistro/Home | 15 | 15 | 0 | 1 | needs the engine |
| life/Board | 12 | 12 | 0 | 0 | compiled |
| notes/Page | 7 | 7 | 0 | 2 | needs the engine |
| register/Detail | 0 | 0 | 0 | 0 | compiled |
| register/Page | 2 | 2 | 0 | 0 | compiled |
| rooms/Desk | 0 | 0 | 0 | 0 | compiled |
| rooms/Rooms | 13 | 13 | 0 | 1 | needs the engine |
| rooms/Seats | 4 | 4 | 0 | 0 | compiled |
| signup/Page | 7 | 7 | 0 | 0 | compiled |
| stock/Page | 5 | 4 | 1 | 0 | needs the engine |
| all 14 | 125 | 124 (99.2%) | 1 | | 10 compiled |

| What needs the engine | Times | Screens |
| --- | ---: | --- |
| an input bound to a value that is Int | 2 | bistro/Home, rooms/Rooms |
| a window of the rows of a flow | 1 | notes/Page |
| the event cancel | 1 | notes/Page |
| an expression that is preview | 1 | stock/Page |

After the first step it was 112 of 124 (90.3%), and 8 screens whole: a tuple and its places, a range, a function
given to `map`, `has` of a set, `contains` of a text, `/` and `%`, and an event with a condition were written since,
each with its rule in `runtime/values.js`.

## A screen that needs the engine

One expression of the 125 is the engine's: `preview after_buy()` of `examples/stock`, which runs an effect ahead of the
server to show what it would give. The page of such a screen carries the engine as the page of today does. The
files of a page, as Brotli sends them:

| | Compiled | With the engine, as today |
| --- | ---: | ---: |
| `examples/life`: script, styles and page | 6.58 KB | 405.7 KB |
| `examples/signup`: script, styles and page | 6.31 KB | 405.7 KB |
| of them the engine (`runtime.wasm`) | 0 | 392.3 KB |

So a screen that needs the engine is where every screen is today, and no worse: the second level of the design
fetches the engine for that screen alone. Of these 14 screens it is one.

## The compiled pures beside the evaluator

`conform.sh`, in Node 22 (V8) here, and in a page of Chromium 153, Firefox 155 and WebKit 26.6 in the workflow, where
every run gave the same counts.

### By the record of the conformance suite

The pures of each program of `conformance/cases` as a window is sent them, written as JavaScript, called on the
arguments of `conformance/spec/eval.jsonl`, and their bytes held to the record.

```
153 programs, 491 pures: 236 written as JavaScript, 255 need the engine
4245 calls in the record, 2262 of pures written as JavaScript:
  1935 gave the bytes of the record
  327 said they need the engine as they ran, 149 of them where the evaluator stops
  0 gave another value
  0 failed otherwise

Why a pure needs the engine:
    52  an expression that is block
    33  an expression that is match
    18  an expression that is record
    14  the method sum
    13  an expression that is index
    12  the method fold
     9  the method count
     7  a pure which calls itself
     7  a pure which the screen was not given
     7  the method mean
     6  the method filter
     6  a pure which needs the engine
     4  the method max_by
     4  an expression that is money
     4  the method parse
     4  the method first
     3  the method default
     3  the method trim
     3  an expression that is number
     3  the method sort_by
     3  an expression that is currency
     3  a shape asked of a value
     3  the method length
     2  the method sort
     2  the method of
     2  the method filter_map
     2  the method divide
     2  the method join
     2  the method percent
     2  the method split
     2  the method starts_with
     2  the method short
     2  the method min_by
     2  the method last
     1  the method year
     1  the method or_err
     1  the method modulo
     1  the method upper
     1  the operator &
     1  the method rotate_left
     1  the method hypot
     1  the method times
     1  the method sha256
     1  the method all
     1  a value asked whether it is the tag tokens.Number
     1  a value asked whether it is the tag Voucher

Why a call the evaluator answers needs the engine as it runs:
    33  + of these
    32  an order of these
    30  the name
    23  / of these
    23  * of these
    21  - of this
     8  - of these
     7  % of these
     1  == of these
```

In a page of each browser:

```
chromium 153.0.8010.12: 236 pures written as JavaScript, 2262 calls: 1935 gave the bytes of the record, 327 said they need the engine (149 where the evaluator stops), 0 gave another value, 0 failed otherwise
firefox 155.0: 236 pures written as JavaScript, 2262 calls: 1935 gave the bytes of the record, 327 said they need the engine (149 where the evaluator stops), 0 gave another value, 0 failed otherwise
webkit 26.6: 236 pures written as JavaScript, 2262 calls: 1935 gave the bytes of the record, 327 said they need the engine (149 where the evaluator stops), 0 gave another value, 0 failed otherwise
```

### By the calls made for the edges

`tools/edges/edges.sky` is 43 pures, one for each operation the prototype writes. `tools/edges.mjs` calls each on
every pairing of 31 whole numbers (zero and near it, the ends of 32 bits, the roots of 2^53 and of 2^63, both sides
of 2^53, the ends of 64 bits), of 24 texts (nothing, a letter of two bytes and the same in two characters, a
character of two units of UTF-16 beside those just under it), and of true and false. The evaluator itself writes
what each call gives (`tools/pures record`).

```
1 programs, 43 pures: 43 written as JavaScript, 0 need the engine
26214 calls in the record, 26214 of pures written as JavaScript:
  18752 gave the bytes of the record
  7462 said they need the engine as they ran, 1497 of them where the evaluator stops
  0 gave another value
  0 failed otherwise

Why a pure needs the engine:

Why a call the evaluator answers needs the engine as it runs:
  1361  an order of these
  1044  == of these
   822  % of these
   553  - of these
   483  * past
   472  / of these
   468  + of these
   342  * of these
   179  a range of these
   117  - past
   109  + past
    15  - of this
```

In a page of each browser:

```
chromium 153.0.8010.12: 43 pures written as JavaScript, 26214 calls: 18752 gave the bytes of the record, 7462 said they need the engine (1497 where the evaluator stops), 0 gave another value, 0 failed otherwise
firefox 155.0: 43 pures written as JavaScript, 26214 calls: 18752 gave the bytes of the record, 7462 said they need the engine (1497 where the evaluator stops), 0 gave another value, 0 failed otherwise
webkit 26.6: 43 pures written as JavaScript, 26214 calls: 18752 gave the bytes of the record, 7462 said they need the engine (1497 where the evaluator stops), 0 gave another value, 0 failed otherwise
```

A call that asks for the engine where the evaluator answers is the rule at work: a whole number past 2^53, which
JavaScript does not hold exactly, is never computed with here.

## The compiled screens beside the window of today, in each browser

`run.sh check` with the sides `skelpy compiled together` (the 36 things of `compare/pages/check.ts`), and
`beside.sh` (two screens of `examples/` that use what the three programs do not, 11 things), in the workflow. Each
browser was run twice, and Firefox a third time; a cell says what every run of the browser showed, but where it says
otherwise:

| | Chromium 153 | Firefox 155 | WebKit 26.6 |
| --- | --- | --- | --- |
| booking, 10 things | the same | the same | the same |
| teams, 15 things | the same | the same in two runs; in the first, 14, and at one the window of today put the focus on `main`, the compiled screens on the heading | the same |
| courses, 11 things | the same | the same | the same |
| life, 5 things | the same | the same | the same |
| signup, 6 things | the same | the same | the same |
