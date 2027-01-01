# What the prototype measured

1 January 2027, on `main` at 665926c. One machine of four cores, Chromium 159, the middle value of three rounds, the
sides measured one after the other in each round (`run.sh measure`), nothing else running. The programs are the three
of `projects/`: booking, teams, courses. Firefox and WebKit are not on this machine, so nothing here was run in them.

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
| The 36 things `compare/pages/check.ts` does | all the same | one differs | all the same | all the same | all the same |
| Expressions of the 14 screens written as JavaScript | over 95% | under 80% | 90.3% (112 of 124): neither | the same | the same |
| Pure calls of the conformance record that give other bytes | none, in three browsers | one the engine cannot take | none of 1,676, in V8 alone | the same | the same |

In one sentence each:

- **Alone, every measure of weight, speed and memory confirms.** A first visit is a seventieth of today's (414 to 420
  KB) and a third of Svelte's (18 to 19 KB). The first paint on a phone is 2.4 s today, 0.60 to 0.61 s with Svelte,
  0.54 to 0.55 s here.
- **With the server of today, not changed, the weight is not confirmed**: the first frame of the socket carries the
  nodes and the pures of the screen again (4.5 to 10.7 KB), which a compiled screen holds already. Taken out (Lean), a
  first visit is 8.2 to 8.6 KB. The 2.2 KB more than alone is the connection: the deltas of a list, the addresses, the
  calls not answered yet.
- **How much is written is not confirmed and not refuted** (90.3%, between 80% and 95%). Of the 12 expressions left,
  eleven are parts of the language the prototype did not write (a tuple and its places, `map`, `has`, `contains`), and
  one (`preview`) is for the engine by its nature.
- **That the results are the same holds as far as it was tried**: 1,676 calls gave the bytes of the record, none gave
  other bytes. It was tried in V8 alone, on the two fifths of the pures the prototype writes.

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
4. **Where the focus goes at an arrival depends on a frame in the window of today.** The server answers a `go` with a
   screen of no rows and then a patch with the row; the window of today draws at the next frame, so it has both. A
   window that draws as the frame arrives focuses another element. The compiled screen waits for the frame as well.
5. **Memory follows what the page holds, not the engine alone**: 20 to 22.5 MB today, 11.7 to 12.6 MB compiled and
   alone, under each of the three others (12.9 to 13.6 MB). Together is 15 MB, and Lean is 13.0 to 13.5 MB: the
   difference is the nodes and pures the first frame carries, decoded and never read.
6. **The conformance record does not reach every edge of the compiled part.** A `*` that gives a wrong product is
   caught 357 times and a `<` that reads as `<=` four times, but a `*` that no longer stops past 2^53 is caught by no
   case. Proof of "the same" needs cases made for the edges, beside the record.

## What the prototype is not

- It is not Front. The page script of today does what `runtime/` does not: a dialog, a focus kept through a paint, a
  window off the network, a `tell`, a text in the language of the reader, an input that answers at each key, a window
  of the rows of a flow. Each adds weight, and the numbers above are a floor. The estimate of the research (under 15
  KB with all of it) is still an estimate.
- The engine is not reached for what the compiler does not write: a screen that needs it does not build here. Six of
  the 14 screens are so, five of them for parts of the language or of the page that were not written.
- The compiler is 557 lines of JavaScript that read what `skelpy build` wrote. The starts of a screen's own values are
  read from its source by a pattern, and a sentence is written in English alone.
- Alone, the page needs what tells it the values: 134 lines here for the three programs (`hosts/port/`), beside the
  156 to 176 lines of socket a page of React, Vue or Svelte has in `compare/pages`.
- What a paint may cost (ten million steps), and a text near 16 MiB, are bounds of the engine the compiled code holds
  only in part: it stops at a text past a third of the bound, and counts no steps.
- One visit of the Vue page never told its first paint in the second round (`measure.ts` waited two minutes). The
  side was measured again; the cause was not looked for.

## The numbers

The middle value of three rounds. A time "until painted" falls on a frame of the browser, so differences under a
frame say little; the work of the main thread is the steady measure.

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

`tools/cover.mjs` on the three programs of `projects/` and the seven of `examples/`. A part of the page not drawn is a
thing the runtime lacks, not an expression.

| Screen | Expressions | Written as JavaScript | Need the engine | Parts of the page not drawn | The screen whole |
| --- | ---: | ---: | ---: | ---: | --- |
| booking/Page | 15 | 15 | 0 | 0 | compiled |
| teams/Projects | 13 | 13 | 0 | 0 | compiled |
| teams/Start | 8 | 8 | 0 | 0 | compiled |
| courses/Home | 24 | 24 | 0 | 0 | compiled |
| bistro/Home | 15 | 15 | 0 | 1 | needs the engine |
| life/Board | 12 | 4 | 8 | 0 | needs the engine |
| notes/Page | 7 | 7 | 0 | 2 | needs the engine |
| register/Detail | 0 | 0 | 0 | 0 | compiled |
| register/Page | 2 | 2 | 0 | 0 | compiled |
| rooms/Desk | 0 | 0 | 0 | 0 | compiled |
| rooms/Rooms | 13 | 13 | 0 | 1 | needs the engine |
| rooms/Seats | 4 | 4 | 0 | 0 | compiled |
| signup/Page | 6 | 3 | 3 | 1 | needs the engine |
| stock/Page | 5 | 4 | 1 | 0 | needs the engine |
| all 14 | 124 | 112 (90.3%) | 12 | | 8 compiled |

| What needs the engine | Times | Screens |
| --- | ---: | --- |
| a place of a tuple | 4 | life/Board |
| an input bound to a value that is Int | 2 | bistro/Home, rooms/Rooms |
| the method map | 2 | life/Board |
| the method contains | 2 | signup/Page |
| the method has | 1 | life/Board |
| an expression that is tuple | 1 | life/Board |
| a window of the rows of a flow | 1 | notes/Page |
| the event cancel | 1 | notes/Page |
| the pure has_at, which needs the engine | 1 | signup/Page |
| an event with a condition | 1 | signup/Page |
| an expression that is preview | 1 | stock/Page |

## The pures beside the conformance record

`conform.sh`: the pures of each program of `conformance/cases` as a window is sent them, written as JavaScript, run in
Node 22 (V8) on the arguments of `conformance/spec/eval.jsonl`, and their bytes held to the record.

```
153 programs, 491 pures: 204 written as JavaScript, 287 need the engine
4245 calls in the record, 1942 of pures written as JavaScript:
  1676 gave the bytes of the record
  266 said they need the engine as they ran, 119 of them where the evaluator stops
  0 gave another value
  0 failed otherwise

Why a pure needs the engine:
    52  an expression that is block
    33  an expression that is match
    15  the operator /
    14  the method sum
    14  an expression that is record
    13  an expression that is index
    12  the method fold
    11  a pure which needs the engine
     9  the method count
     8  the method contains
     8  the method map
     7  a pure which the screen was not given
     7  the method mean
     6  a pure which calls itself
     4  the method max_by
     4  the operator %
     4  an expression that is money
     4  the method parse
     4  the method first
     3  the method filter
     3  the method default
     3  an expression that is tuple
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
     2  the method short
     2  the method min_by
     2  the method last
     1  the method year
     1  the method or_err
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
    32  an order of these
    32  + of these
    30  the name
    23  * of these
    21  - of this
     8  - of these
     1  == of these
```
