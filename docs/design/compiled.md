# Screens compiled to JavaScript

Status: built in part, step E6 of the [foundation roadmap](../foundation-roadmap.md), designed on 1 January 2027. The owner chose this way after a research and a prototype that was measured and thrown away. It is built in parts, each weighed and timed before the next begins; [the parts](#the-parts) says which are done, and this page is changed where a part finds better.

## The problem

A page of Skelpy carries the engine of the language. The window is one module of WebAssembly, the same for every program: the evaluator, the values, the painter, and what Rust brings with them, 381 KB on the network, beside 12.6 KB of script. The server tells it the screen, and it interprets it.

[The screens side by side](../compare.md#the-screens-side-by-side) says what that costs. A first visit is 401 to 408 KB where a page of React is 62, one of Vue 23 to 25, and one of Svelte 18 to 19. On a phone's network the first screen is painted after 2.4 s, where the three others take 0.64 to 0.85 s. A tab holds 20.5 to 22 MB more than an empty one, against 13 to 14. And each change costs more work than in Svelte, because an interpreter finds at each paint what a compiler would have written once.

The screens do not ask for it. The 14 screens of `projects/` and `examples/` hold 125 expressions by the prototype's count, nearly all a name read, a field, a count, a comparison, a sum, a text with holes. The prototype computed 124 of them with no engine at all; the one left is a `preview`, which is the engine's by what it is.

Fewer lines to write do not make up for a page that is slow to come. So the structure changes, and what was built for the window of today is let go of where the new one does it better: nobody uses Skelpy yet, and nothing is kept for the sake of what was.

## What is built

1. **Each screen is compiled to a module of JavaScript.** `skelpy build` writes it, and a server writes those of its own program. The fixed part of a screen is HTML that the browser copies, each part that changes is one line that says which names it reads, and the rows of a list are kept by their keys. Nothing is tracked while the page runs, and no copy of the page is compared with another. Beside the modules is one common piece, the same for every program.
2. **The engine is the reserve of an expression.** What JavaScript would not compute exactly as the engine does is not compiled. The evaluator, compiled to WebAssembly, computes that expression, and only a page that has such an expression fetches it.
3. **A Skelpy server sends a compiled page no screen.** The nodes and the pures of a screen are in its module, so the frames say the values alone. This is what Skelpy Back adds, and nothing above waits for it.

The first two are Skelpy Front whole, and they need no Skelpy server: the same module draws in the page of an application that has its own ([a screen in any page](pieces.md#skelpy-front-a-screen-in-any-page)). A piece [stands alone](pieces.md#a-piece-stands-alone), so nothing here is fast because another piece is there. What was looked at and left is [below](#what-was-left).

## The rule of the same result

Two things now compute the expressions of a screen, the compiled code and the engine, and two executors can come apart. The rule that keeps them together is that the compiled code never guesses.

- **The list is closed.** An operation is compiled only when JavaScript gives, for every value of the kinds it reads, the value the engine gives. The compiler knows the kind of every expression, since the checker worked it out (`Program::types`), so a sum of two `Int` is compiled and a sum of two `Decimal` is not. What is not on the list is the engine's, and `skelpy build` says which screen and which expression.
- **A value that leaves the list is the engine's too.** A whole number is a number of JavaScript while it stays within 2^53, which holds every count and every price a page shows. One that would pass it, a text near the longest a text may be, a range of more than a million: the compiled code stops and gives the expression to the engine. A slow right answer is given, and never a wrong one.
- **The same tests hold both.** Every compiled operation is called with the record of the conformance suite, with calls made for its edges, where JavaScript and the engine could part (2^53, a division of each sign, the zero with a sign, texts whose order in UTF-16 is not their order in UTF-8), and with expressions made at random, and must give the bytes the evaluator gives. CI does it in Chromium, Firefox, and WebKit.
- **A mistake made on purpose is caught.** Each rule of what compiled code computes with keeps a mistake, which the check makes in a copy and must see said by a call ([the expressions](#the-expressions)).

## The expressions

The first part is on `main`: the compiler of an expression, what the compiled code computes with, and the proof that holds both to the evaluator. No page uses it yet; the screens are the next part.

**The compiler** is `crates/skelpy-front`. It reads the program the checker made and depends on `skelpy-core` alone. Given a pure it writes a function of JavaScript, or refuses with the reason, so a build knows which expressions are the evaluator's before any page runs. The kinds the checker found say what is compiled at all. What the compiled code computes with (`crates/skelpy-front/js/values.js`) is on its guard as well: each operation reads the values it is sure of and leaves the expression to the evaluator at any other, a value that was forgotten where a number was asked, a number past 2^53, a text near the longest a text may be.

**The list today.** Whole numbers, their five operations and their order; texts, joined, ordered, and with holes; true and false, `and`, `or`, `not`, and `if`; `is none`, `is some`, `is ok`, and `is err` with the name each binds, and a tag asked by its name; `some`, `ok`, `err`, a list and a tuple written out, a place of a tuple, a field of a record, a person's field, a range, a name the program shares, and a call of a pure that is compiled. Of the methods, the four that the screens of the repository call: whether a text `contains` another, the `length` of a text, a list, a map, or a set, whether a map or a set `has` a key that is a whole number, a text, true or false, an identity, a tag, or a tuple of these, and `map`, what a function written there gives of each value of a list or of each number of a range. Where the evaluator makes one loop of a `map` and of what is asked after it, compiled code makes a list at each: the values are the same, and the steps counted are more. Every other method, whatever else is asked of each value of a list, lines, a `match`, a record written out, a number that is no `Int`, and a pure that takes kinds or reaches itself are the evaluator's for now. The list grows by one operation at a time, each read against the evaluator first.

A set and a map are found in by a key made once for each, a text that two values give when the evaluator holds them for one key and no others do, so a key is found without the order of the keys being said a second time. A key of another kind, an amount, a day, a number that is no `Int`, leaves the whole to the evaluator.

**Steps.** What is worked out at one time may take ten million steps, and the evaluator stops what takes more ([steps](../reference.md#steps)). Compiled code counts no fewer: four for each node of a function as it is entered, more than the evaluator counts of it whichever way it goes, the same of the function of a `map` at each of its turns, and what each operation reads. So what would stop in the evaluator is never answered by compiled code. It is given to the evaluator, which says so. The count is an upper bound and not the evaluator's own, so a loop of hundreds of thousands of turns is given to the evaluator before the evaluator itself would stop: slower there, and right.

**The proof** is `conformance/compiled` and `scripts/compiled.ts` ([the compiled code](../../conformance/README.md#the-compiled-code)). The tool compiles the pures of three sets of programs: those of the suite's record, `edges.sky`, where each operation of the list is a pure, and programs made at random from a seed. It asks the evaluator for each call as it runs, with the arguments of the record and with those made for the edges: whole numbers around 2^53 and around its root, a division of each sign and by zero, texts whose order in UTF-16 is not their order in UTF-8, texts of thousands of units, records with a person's fields, forgotten ones among them, lists, sets, and maps of none, one, a few, and seventy of these, lists that hold what was forgotten, and for every parameter what was forgotten, what is sealed, a person's value, none, and a value of another kind. The script makes the same calls in Node and in a browser. A call gives the bytes the evaluator gives, having counted no fewer steps, or it is left to the evaluator. Anything else fails the check, and CI runs it in Chromium, Firefox, and WebKit.

On 1 January 2027 that is 586 pures compiled, 220 of the 498 of the suite's record, 116 of the edges, and 250 at random, and 82,864 calls, of which JavaScript answers 46,600 and none is apart. Forty more programs at random, 306,785 calls, had none apart either.

**Mistakes made on purpose.** `conformance/compiled/mistakes.js` keeps one for each rule of what compiled code computes with that a call can tell, 58 of them: a division rounded down, what was forgotten read as not none, two texts compared with no steps counted, a tuple that is the same key with its parts in another order. The script makes each in a copy and fails unless a call says it, so a rule whose calls are lost is found by the check and not by a page. Writing them found calls that were missing: no pure showed an identity in a text, no set held two keys that a key written without where its parts end takes for one, and no function of a `map` had operations enough for its turns to count more steps than those of a small one. A mistake gives another value, a value where the evaluator stops, or fewer steps; code that only leaves more to the evaluator is slower and right, and no call can tell it. The compiler's own mistakes were made by hand on the same day, 31 of them, `and` written as `or`, a place of a tuple off by one, a number past 2^53 written into the module, a turn of a `map` that counts the steps of one expression, and each was said by a call or by the tool, which fails when a pure of `edges.sky` named `engine_` is compiled or any other of them is not.

## What a compiled screen is

A module that exports the names the screen reads, each with a bit; what its own values start as; and one function that draws it. Drawing copies a template and returns a block: its first and last node, and `p(d)`, which draws again the parts that read what changed. `d` holds a bit for each name that changed, so a part that reads none of them costs one comparison. A screen that reads more names than a number holds bits takes several numbers, and the compiler writes which.

A list is an anchor and its rows, each a block of its own kept by its key. A row that is the row it was is not drawn again. One that changed is drawn where it is. One that is new is made, and only the rows out of place are moved.

The common piece is what no screen says again: the window, the calls on their way and why one was refused, a form that sends one call at a time, the name of the tab, the focus at an arrival, and what the window says over its page. What only some screens use is a module of its own, fetched by the screens that use it: a dialog, a window of the rows of a flow, a widget in its frame, the checks of `skelpy dev`.

## Alone, and with a Skelpy server

A compiled screen knows nothing of where its values come from. A host gives them, `show` and `take`, and is asked what the window cannot do alone: `call`, `go`, `back`, and `set`.

- **Alone**, the host is the page of an application: it gives the screen what it fetched and is asked what the screen calls, as `given` says ([pieces](pieces.md#skelpy-front-a-screen-in-any-page)). Step H1 builds the element around it and the kinds `skelpy client` writes. This step builds the module, and measures it alone against the ports of [the comparison](../compare.md), the servers the pages of React, Vue, and Svelte speak to.
- **With Skelpy Back**, the host is the connection, which speaks [the protocol of a window](../spec/protocols.md#a-window) in JavaScript: the hello, the screen whole and then what changed, the rows of each flow by their keys, the calls sent again and answered once, the address and the history. `crates/skelpy-client` goes on saying the same protocol in Rust, for a client that is no browser (G2), and the cases of the protocol hold both. The client `skelpy client typescript` writes for a page (G3) is built on this connection too: a page that only calls a program is not sent an engine either.

## The engine as a reserve

The reserve is the evaluator and the bytes of a value, compiled to WebAssembly, with no painter and no session. Beside the module of a screen that needs it, the build writes the expressions the compiled code does not compute and the pures they reach. The compiled part gives the engine the values the expression reads and draws what it answers.

A screen the build knows to need the engine fetches it with its module and paints once both are there. One that comes to need it while it runs, by a number past 2^53, fetches it then: the part keeps what it showed until the answer comes, and is drawn again.

Once every screen of the repository draws compiled, the window of today goes: its painter, its operations, and the script that applied them.

## What it costs

Skelpy says each rule once, and this says two of them twice. It is a price, paid knowingly, for what it buys in four fields: what a browser downloads, when the first screen is painted, the work of a change, and the memory of a tab.

- **An expression has two executors**, the compiled code and the evaluator. What holds them together is [the rule of the same result](#the-rule-of-the-same-result): a closed list, a value that leaves it given to the evaluator, and the same calls asked of both in three browsers.
- **The protocol of a window has two speakers**, `crates/skelpy-client` in Rust and the connection in JavaScript. A client in WebAssembly with no painter and no evaluator is still what Rust brings with it, and a page that waits for it paints late. What holds the two together is the cases of the protocol, which are asked of both.
- **The bytes of a value are read in two languages**, for the frames of a socket. The specification of the bytes and its cases hold both readers, as they already hold the reader of the conformance suite, which is written apart on purpose.

What is not said twice is the language: its syntax, its checker, and its kinds are in `skelpy-core` alone, and the compiler of a screen is one more reader of the program the checker made.

## What it is held to

Measured as [the comparison](../compare.md#what-a-page-is-asked) measures, on its three programs, alone and with a Skelpy server:

| | Today | Held to | React, Vue, Svelte |
| --- | ---: | ---: | ---: |
| A first visit, KB the network carried | 401 to 408 | under 15 | 62, 23 to 25, 18 to 19 |
| A first visit on a phone, s to the first paint | 2.4 | 0.64 at most | 0.85, 0.66 to 0.68, 0.64 to 0.65 |
| A click that changes only the page, µs | 72 | 11 at most | 31, 17, 11 |
| A change another window made, on a small screen, ms of the main thread | 0.69 to 0.73 | 0.67 at most | 0.78 to 0.81, 0.71 to 0.74, 0.57 to 0.67 |
| The same, a row of a hundred | 1.56 to 1.63 | 1.8 at most | 1.8 to 2.3, 1.8 to 2.1, 2.0 to 2.1 |
| The memory of a tab over an empty one, MB | 20.5 to 22 | 13 at most | 13.5 to 13.8, 13.5 to 13.9, 12.9 to 13 |

The numbers of today and of the three others are those of [the comparison](../compare.md#the-numbers-of-the-screens), but the work at a change of today's window, which is as the prototype measured it after [a paint was made to draw what changed](views.md#what-a-paint-draws), beside a Svelte it found at 0.49 to 0.52 ms and 1.49 to 1.53 ms on the same day. The bounds were set before the prototype, which met them with less than a whole window: 5.7 to 6.3 KB, 0.54 to 0.55 s, 0.43 to 0.46 ms, 1.29 to 1.46 ms, and 11.7 to 12.6 MB, alone. They are where the work starts: a bound that is met is pushed until Skelpy is ahead, or what stops it is measured and written.

It is held to three things that are not numbers as well: the 36 things `compare/pages/check.ts` does show the same in the three browsers, no call gives another value than the evaluator gives, and every screen of `projects/` and `examples/` draws.

## The parts

Each part ends on `main` with its tests, its weight, and its times.

1. **The expressions.** The compiler of an expression and what it computes with, held to the evaluator by the record, by the edges, and by expressions at random, in the three browsers. Its first base is on `main` ([the expressions](#the-expressions)), and the list grows from there.
2. **The screens.** The compiler of a template, the common piece, and `skelpy build` writing the modules; each screen of the repository compiled, and drawn beside the window of today.
3. **The connection.** The protocol of a window in JavaScript, and a server that serves the compiled page of its program.
4. **The reserve.** The evaluator as a module of its own, and an expression given to it.
5. **The rest of a window.** A dialog, the focus kept through a paint, the window off its network, what an effect tells the window, a text in the language of its reader, an input bound to a number, the rows of a flow moved; each weighed as it is added. The window of today is removed.
6. **With Skelpy Back.** A compiled page says so in its `hello` and is sent no nodes and no pures.
7. **Measured again.** The screens side by side, run again whole, with the documents and the site.

## What was left

- **A page drawn by the server, or resumed from it, as the base.** It gives the fastest first paint there is, and it needs a Skelpy server: Skelpy Front alone would be slow again. It may come later as what Skelpy Back adds.
- **A smaller window.** Without its interpreter of screens the window is still the evaluator, the values, and Rust's library, 130 to 200 KB by the measure of what it is made of.
- **The interpreter specialised to each screen** (the first Futamura projection, as `weval` does it). Faster, and several times larger, where the weight is the problem.
- **The engine in a worker.** It takes the work off the main thread and none of the weight off the network.
