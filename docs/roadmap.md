# Roadmap

Version 0.1 is one process and one log. An effect runs on a snapshot of that log and appends one event, or nothing. That is the guarantee this repository holds, and the tests pin it down.

The list below is what comes after. Nothing here is part of 0.1, and none of it weakens `allow`, views, secrets, or personal data.

## Now

One machine. Hundreds of people on a shared screen, not tens of thousands of sockets and not thousands of commits a second. Every commit is an append and an `fsync` on the same thread that builds the patches.

## Milestone: many domains

A domain is the unit that has one log and today's transaction.

The compiler is told which shared values belong to which domain. An effect that reads or writes two domains does not compile. That is the same rule as today: an effect is either a transaction on shared state, or a call that waits on the outside, never both. A call that waited across domains would hold the transaction open for the whole trip, and a crash between the reply and the append could run it twice.

Crossing a domain is a later effect. The first domain commits the intention. A following effect, on the other domain, applies the result. Inside a domain the guarantee stays the one from 0.1: one commit, or none. Between domains the outcome is eventual. A window reads the latest commit of its own domain. It does not read a draft from another machine.

`allow`, views, secrets, and personal fields do not get looser because there are more machines. A field a view does not list still does not travel. A `secret` still does not appear in a patch. The compiler keeps rejecting what must not cross. The protocol between nodes carries only values the type system already allowed out.

This is not absolute consistency at an unbounded scale. The absolute consistency stays inside the domain. The scale grows by adding domains, not by making one log pretend to be many.
