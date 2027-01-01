# Open problems

Bugs, holes, and gaps that are known and not fixed. This is not [known limits](limits.md), which are things not built yet, and it is not [design limits](design-limits.md), which are rules kept on purpose. Everything here is a mistake, or a thing that is said and not true.

When a problem is fixed, its entry is deleted in the same commit as the fix, and the [changelog](../CHANGELOG.md) says what changed. When a new one is found, it is added with a way to see it. Nothing stays here as history.

Each entry has a number that is not reused, how bad it is, how to see it, and what the fix should be. `high` is a way to break what the language promises or to write outside the program. `medium` is a wrong result without an error, or a rule that can be walked around. `low` is noise, a missing check that costs nothing, or a doc that disagrees with the code.

Found by reading and running the code on 5 December 2026, at `f331c20`. The first pass (I-23 and the entries that were fixed since) was one reader. The second pass was six readers at once, each with its own area: the compiler front half, the runtime and the log, the server and the browser client, the packages and the command line and the release, the documents against the code, and six new programs written as a demanding user would write them. Every entry below was reproduced by running something, except where it says it was read in the code. Each entry names a way to see it and the fix that was judged the best one, not the quickest. Entries that share a cause are one entry, because they have one fix. New things that these problems suggest are in the [roadmap](roadmap.md), each with the number of the problem it comes from.

The order is by what a wrong result costs. Inside a level, the entries that other entries depend on come first.

## High

None open.

## Medium

**I-74. The focus at an arrival depends on a frame.** Found on 1 January 2027, holding the compiled screens to the window in three browsers.
*See it:* in `projects/teams`, a person who makes a company is taken to its screen, whose heading is the company's name. The effect writes the name's copy with `after 0.ms`, a second event, so the server sends the screen with no heading, then the answer of the call, then a patch with the heading: three frames of the socket. The window paints at the next frame of the display and puts the focus on the first heading of what it painted, or on the screen. With the frames as they come the focus is on the heading; with each held 60 ms (`routeWebSocket` of Playwright), four runs of four put it on `main`. In Firefox it fell on `main` in one run of three with nothing held.
*Why it matters:* a person who reads with a screen reader is told the name of the place in one run and not in another, and a check that looks at the focus after an arrival fails now and then. The check of the compiled screens alone is held to the page of Svelte in CI for that reason, and not to the window.
*Fix:* both ends. The server runs what fell due in a turn before it tells its windows what the turn changed, so a screen a person is taken to is sent whole, in one frame where it is three. And the compiled window puts the focus by the screen as it is given, never by a frame of the display, as `front.js` does already: the window of today goes when every screen is compiled ([step E6](design/compiled.md#the-parts)).

## Low

None open.
