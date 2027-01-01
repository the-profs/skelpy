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

The first part: the compiler of an expression, what the compiled code computes with, and the proof that holds both to the evaluator. [The screens](#the-screens), the second part, are built on it.

**The compiler** is `crates/skelpy-front`. It reads the program the checker made and depends on `skelpy-core` alone. Given a pure it writes a function of JavaScript, or refuses with the reason, so a build knows which expressions are the evaluator's before any page runs. The kinds the checker found say what is compiled at all. What the compiled code computes with (`crates/skelpy-front/js/values.js`) is on its guard as well: each operation reads the values it is sure of and leaves the expression to the evaluator at any other, a value that was forgotten where a number was asked, a number past 2^53, a text near the longest a text may be.

**The list today.** Whole numbers, their five operations and their order; texts, joined, ordered, and with holes; true and false, `and`, `or`, `not`, and `if`; `is none`, `is some`, `is ok`, and `is err` with the name each binds, and a tag asked by its name; `some`, `ok`, `err`, a list and a tuple written out, a place of a tuple, a field of a record, a person's field, a range, a name the program shares, and a call of a pure that is compiled. Of the methods, the four that the screens of the repository call: whether a text `contains` another, the `length` of a text, a list, a map, or a set, whether a map or a set `has` a key that is a whole number, a text, true or false, an identity, a tag, or a tuple of these, and `map`, what a function written there gives of each value of a list or of each number of a range. Where the evaluator makes one loop of a `map` and of what is asked after it, compiled code makes a list at each: the values are the same, and the steps counted are more. Every other method, whatever else is asked of each value of a list, lines, a `match`, a record written out, a number that is no `Int`, and a pure that takes kinds or reaches itself are the evaluator's for now. The list grows by one operation at a time, each read against the evaluator first.

A set and a map are found in by a key made once for each, a text that two values give when the evaluator holds them for one key and no others do, so a key is found without the order of the keys being said a second time. A key of another kind, an amount, a day, a number that is no `Int`, leaves the whole to the evaluator.

**Steps.** What is worked out at one time may take ten million steps, and the evaluator stops what takes more ([steps](../reference.md#steps)). Compiled code counts no fewer: four for each node of a function as it is entered, more than the evaluator counts of it whichever way it goes, the same of the function of a `map` at each of its turns, and what each operation reads. So what would stop in the evaluator is never answered by compiled code. It is given to the evaluator, which says so. The count is an upper bound and not the evaluator's own, so a loop of hundreds of thousands of turns is given to the evaluator before the evaluator itself would stop: slower there, and right.

**The proof** is `conformance/compiled` and `scripts/compiled.ts` ([the compiled code](../../conformance/README.md#the-compiled-code)). The tool compiles the pures of three sets of programs: those of the suite's record, `edges.sky`, where each operation of the list is a pure, and programs made at random from a seed. It asks the evaluator for each call as it runs, with the arguments of the record and with those made for the edges: whole numbers around 2^53 and around its root, a division of each sign and by zero, texts whose order in UTF-16 is not their order in UTF-8, texts of thousands of units, records with a person's fields, forgotten ones among them, lists, sets, and maps of none, one, a few, and seventy of these, lists that hold what was forgotten, and for every parameter what was forgotten, what is sealed, a person's value, none, and a value of another kind. The script makes the same calls in Node and in a browser. A call gives the bytes the evaluator gives, having counted no fewer steps, or it is left to the evaluator. Anything else fails the check, and CI runs it in Chromium, Firefox, and WebKit.

On 1 January 2027 that is 591 pures compiled, 220 of the 498 of the suite's record, 121 of the edges, and 250 at random, and 83,258 calls, of which JavaScript answers 46,710 and none is apart. Forty more programs at random, 306,785 calls, had none apart either.

**Mistakes made on purpose.** `conformance/compiled/mistakes.js` keeps one for each rule of what compiled code computes with that a call can tell, 66 of them: a division rounded down, what was forgotten read as not none, two texts compared with no steps counted, a tuple that is the same key with its parts in another order. The script makes each in a copy and fails unless a call says it, so a rule whose calls are lost is found by the check and not by a page. Writing them found calls that were missing: no pure showed an identity in a text, no set held two keys that a key written without where its parts end takes for one, and no function of a `map` had operations enough for its turns to count more steps than those of a small one. A mistake gives another value, a value where the evaluator stops, or fewer steps; code that only leaves more to the evaluator is slower and right, and no call can tell it. The compiler's own mistakes were made by hand on the same day, 31 of them, `and` written as `or`, a place of a tuple off by one, a number past 2^53 written into the module, a turn of a `map` that counts the steps of one expression, and each was said by a call or by the tool, which fails when a pure of `edges.sky` named `engine_` is compiled or any other of them is not.

## The screens

The second part: the compiler of a screen, what a compiled screen is drawn with, and `skelpy build` writing both. No server serves a compiled page yet, which is the part after. The page of an application can hold one today, and [the screens side by side](../compare.md#the-screens-side-by-side) measures Skelpy Front so, alone against the ports.

**The compiler** is `crates/skelpy-front/src/screen.rs`. It reads a screen as the checker left it, each component put in its place and each expression with its kind, and writes [a module](#what-a-compiled-screen-is), or says what of the screen it does not take, each with the line of the view that writes it. Of the 14 screens of `projects/` and `examples/` it takes 10. The four it leaves are the window's of today until a later part takes what they hold: two bind a control to a whole number (`bistro`, `rooms`), one has a dialog and a list that is a window of its flow (`notes`), and one shows a `preview`, which is the engine's by what it is (`stock`).

**The proof** is `scripts/screens.ts`, which CI runs in Chromium, Firefox, and WebKit ([the compiled screens](../../conformance/README.md#the-compiled-screens)).

- **Each page beside the window of today.** Seven programs of the repository and one written for the edges of a page, `conformance/compiled/page`, are built and served, and a person does things in the window of today, 39 moments in all. At each, a window of today that just opened there must show the page the compiled screen shows when it is given the values the server sent that window: once drawn whole, once in a page kept from the moment before and told what the screen shows now, and again from the sources, each screen a module apart. What is compared is every element with its attributes and whether it is of HTML or of SVG, every text, what each control holds, the name of the tab, and what the window says over its page.
- **What a hand does alone.** A button that gives a value of the window another value, the lid of one row lifted, a text typed in a field: what asks nothing of a server is done in the window of today that just opened and in the compiled page drawn whole, which must be the same page again.
- **What a page does not show.** `conformance/compiled/window.js` holds 27 things of the window itself: the rows of a list kept by their keys and moved only when out of their order, a side left as it is when its condition stops, the values a window starts, keeps, and lets go, the calls on their way, each answered once, a form that sends one call at a time, the focus at an arrival, the page named again when a heading comes, goes, or is put elsewhere.
- **Mistakes made on purpose.** `conformance/compiled/mistakes.js` keeps 141 for what a screen is drawn with, each made in a copy of the source and said by a page or by the window. The compiler's own were made by hand, 64 of them: a part with no bit, a row that keeps the value it was made with, a side not told what changed around it, a template read from HTML where a browser reads it otherwise, an ampersand written as it is. The pages say 56. The tests of what the compiler writes say the other eight, which no page of the proof can: four ask a server, three leave the page as it is and cost it work, and one is the order in which a window starts its values, which these pages are given. A mistake neither said was a case missing from the page program or from the tests, and was added: a key of two values, a side two sides in that alone reads a value, an event that is no click, a screen opened with values.

What a person does that asks a server, a call, another screen, the screen before, is held in two places until the connection is built: the tests of what the compiler writes (`crates/skelpy-front/tests/screens.rs`), and the 36 things `compare/pages/check.ts` does with real clicks in the three programs of the comparison, which CI does in the three browsers with Skelpy Front alone, held to Skelpy's window, as `compare/run.sh same` does with every side. With the connection, every browser script of the repository is run on compiled pages, and a compiled window must send its server what the window of today sends.

**What the proof found.** In the window of today, a value that was forgotten showed the word `forgotten` in a page, and a forgotten field of a person was read otherwise than the program reads it: a page now shows nothing there, and the field is the empty value of its kind, as the evaluator gives. In the new code, before any of it was on `main`: a heading with no hole that comes after its screen did not name the page, a value the window keeps that starts from another was worked out before the other was there, and two conditions of the compiler were dead, since no view comes to them. And one thing was the server's: a person a call takes to a screen was sent the screen as the call ended, before what the call had the clock do at once, `after 0.ms`, which came in a frame after it, so the window of today, which puts the focus at the next frame of the display, put it on the heading in one run and on the screen in another. A server now runs what a turn made fall due at once within the turn, and sends a window a call moved its screen whole at the end of the turn ([a turn](../spec/protocols.md#a-turn-and-what-a-window-may-cost)).

**What it weighs, alone.** For the three programs of the comparison, each compressed with Brotli as a server sends it: `front.js`, what the screens of a program are drawn with, is 3.9 to 4.2 KB (11.7 to 12.4 KB as written), a screen is 0.8 to 1.1 KB (1.9 to 4.6 KB), and the two together are 4.9 to 5.3 KB for a program. The script of the page of a port, which is those with the page's own socket and what gives the screen the port's JSON as values, packed by the tool that packs the pages of the frameworks, is 5.4 to 5.8 KB, where the same page is 16.2 to 17.3 KB with Svelte, 21.6 to 23.4 KB with Vue, and 60.1 to 60.7 KB with React. The window of today is 382 KB. These are the sizes of the files; the first visit on a phone, a change, a click, and the memory of a tab are measured beside the three [when the part is on `main`](../compare.md#the-screens-side-by-side), and the threshold of the whole step, 15 KB at a first visit, is held when a Skelpy server serves the page.

## What a compiled screen is

A module of JavaScript that says four things: what the screen reads of its window, one after the other (`reads`); the names it is opened with (`params`); what each value its window keeps starts as, a function by its name (`starts`); and one function that draws it (`draw`).

**Blocks.** A screen is drawn as blocks: the screen, each side of an `s-if`, each row of an `s-for`. A block copies its template, finds in the copy the nodes that change, and gives its first node, its last, and `p(d)`, which draws again the parts that read what changed. A block inside another is a function written inside the other's, so the row of a list, or what a condition found, is a variable it reads where it is. A block in which nothing changes is the copy of its template and no function of its own.

**Parts and bits.** What changes is a part: a text with holes, an attribute, the condition of an `s-if`, the list of an `s-for`, what a control shows. Each thing a screen reads has a bit, in the order of `reads`: a value of the program or of the window, the rows of a flow, whether a call of an effect is on its way, why its last call was refused, an own value of one instance of a component. `d` holds the bits of what changed, so a part that reads none of them costs one test of a number, nothing is tracked while the page runs, and no copy of the page is compared with another. The first bit is no thing's: it says that what is bound around the block may be another value, as the row of a list that came again. A number holds 32 bits, so the things after the thirtieth share the last one: a part that reads one of them is drawn when any of them changed, which is more work and never another page. A part writes only when what it wrote last is another.

**Templates.** The fixed part of a block is a template, made once for the module and copied at each drawing. The compiler writes it as HTML where a browser reads that HTML to the very nodes the view says, and as the nodes themselves where a browser would read it otherwise: a block written inside a paragraph, a table, what is inside an `<svg>`, an element HTML does not know. A comment holds a place where what comes and goes is put, and between two texts a browser would read as one.

**Lists.** An `s-for` is its rows, each a block kept by its key. A row that is the row it was is drawn again only when it reads something outside it that changed, one whose value is another is drawn where it is, one that is new is made, and only the rows out of their order are moved, which the longest run that stays decides. Two rows of one key are two rows.

**What a page shows of a value** is said once, in the common piece: a hole; an attribute given a value, which is there or not as the value is true or false, and says `true` or `false` where it is of ARIA; an address, which is set only when a page may follow it; what a control holds. What was forgotten and what is sealed show nothing.

**What an element does** is a function on its node. The page listens once for each event, however many elements there are, and gives a click to the elements it passes through, from the one it is on up to the screen. The function counts its steps as an expression does, waits on its condition, and asks the window: a call, with what the names are at that time; another screen; the screen before; a value the window keeps given another value; an own value changed, with its bit.

**The window** is the common piece's. It holds the values by name and the rows of each flow, starts the values the screen keeps, and paints once for all that happens at one time. It holds the calls on their way and why each was refused, a form that sends one call at a time and is cleared when its call commits, the name of the tab, the focus at an arrival, and what the window says over its page. What only some screens use is to be a module of its own, fetched by the screens that use it: a dialog, a window of the rows of a flow, a widget in its frame, the checks of `skelpy dev`.

## What a page downloads

`skelpy build` writes `dist/screens/<Screen>.js`, a module for each screen it compiled, and `dist/front.js`, the common piece of that program: what compiled code computes with, the kinds of a value, and what a screen is drawn with, joined to one module that holds only what the screens of the program reach, without its comments and without the spaces a reader needs. A program that draws no list downloads nothing of lists.

The linker is `crates/skelpy-front/src/link.rs`. It reads JavaScript as its words and no further, which is enough because the sources it joins are this crate's own, written to a form a test holds them to: each thing a module says at its top is one declaration with one name, and a name means the same in every module. So a build runs no tool of another language, and a program is built where nothing but Skelpy is installed.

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

| | The window, 31 December | Held to | React, Vue, Svelte, 31 December | The compiled screens alone, 1 January | React, Vue, Svelte, 1 January |
| --- | ---: | ---: | ---: | ---: | ---: |
| A first visit, KB the network carried | 401 to 408 | under 15 | 62, 23 to 25, 18 to 19 | 7.3 to 7.5 | 62, 23 to 25, 18 to 19 |
| A first visit on a phone, s to the first paint | 2.4 | 0.64 at most | 0.85, 0.66 to 0.68, 0.64 to 0.65 | 0.57 to 0.60 | 0.85 to 0.88, 0.68, 0.64 to 0.66 |
| A click that changes only the page, µs | 72 | 11 at most | 31, 17, 11 | 6 | 34, 20, 12 |
| A change another window made, on a small screen, ms of the main thread | 0.69 to 0.73 | 0.67 at most | 0.78 to 0.81, 0.71 to 0.74, 0.57 to 0.67 | 0.58 to 0.64 | 0.79 to 0.84, 0.79 to 0.82, 0.64 to 0.69 |
| The same, a row of a hundred | 1.56 to 1.63 | 1.8 at most | 1.8 to 2.3, 1.8 to 2.1, 2.0 to 2.1 | 1.61 and 1.94 | 1.96 and 2.39, 1.92 and 2.21, 2.08 and 2.18 |
| The memory of a tab over an empty one, MB | 20.5 to 22 | 13 at most | 13.5 to 13.8, 13.5 to 13.9, 12.9 to 13 | 12.3 to 12.5 | 13.3 to 13.7, 13.5 to 13.8, 12.9 to 13.1 |

The numbers of 31 December are those [the comparison](../compare.md#the-screens-side-by-side) had that day, but the work at a change of the window, which is as the prototype measured it after [a paint was made to draw what changed](views.md#what-a-paint-draws), beside a Svelte it found at 0.49 to 0.52 ms and 1.49 to 1.53 ms on the same day. The bounds were set before the prototype, which met them with less than a whole window: 5.7 to 6.3 KB, 0.54 to 0.55 s, 0.43 to 0.46 ms, 1.29 to 1.46 ms, and 11.7 to 12.6 MB, alone. They are where the work starts: a bound that is met is pushed until Skelpy is ahead, or what stops it is measured and written.

The two columns on the right are the second part measured ([the numbers of the screens](../compare.md#the-numbers-of-the-screens)): the screens `skelpy build` compiles, alone on the server of the three, and the three in the same runs. The compiled screens are ahead of each of the three in every row, but for one change of the six on a small screen, which costs what Svelte's does. Every bound is met but one, in one of two runs: a row changed in a list of a hundred cost 1.94 ms in the runs of the table, over its bound of 1.8, where the three spent 2.18 to 2.39 on the same change, and it cost 1.61 in the runs before them, where the three spent 1.93 to 2.16. The machine differs that much from one run to the next, so the bound is read beside the three of the same run. A page with a Skelpy server is not compiled yet, and the column on the left is still what it is.

It is held to three things that are not numbers as well: the 36 things `compare/pages/check.ts` does show the same in the three browsers, no call gives another value than the evaluator gives, and every screen of `projects/` and `examples/` draws.

## The parts

Each part ends on `main` with its tests, its weight, and its times.

1. **The expressions.** The compiler of an expression and what it computes with, held to the evaluator by the record, by the edges, and by expressions at random, in the three browsers. Its first base is on `main` ([the expressions](#the-expressions)), and the list grows from there.
2. **The screens.** The compiler of a template, the common piece, and `skelpy build` writing the modules, drawn beside the window of today. It is on `main` ([the screens](#the-screens)) with 10 of the 14 screens of the repository; the four left go to the parts that take what they hold. The compiled screens of the three programs of the comparison were measured alone beside React, Vue, and Svelte on 1 January 2027 ([what it is held to](#what-it-is-held-to)).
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
