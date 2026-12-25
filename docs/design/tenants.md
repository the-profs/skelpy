# Organisations kept apart

Status: built, released in 0.5.0, for [roadmap](../roadmap.md) 5.1. The choices below were made with the owner on 10 December 2026: a person may belong to more than one organisation, a row's organisation is a field the compiler adds and fills, and an effect crosses organisations only when it says so. [What building it changed](#what-building-it-changed) says where the program that was built differs from the design, and why.

## The problem

Most programs that sell to companies keep each company's data apart in the same database, by a filter that every query must remember: `where company_id = ?`. One query that forgets it shows one company's data to another. That is what happened to Asana in May 2025, when an AI feature showed data across organisations to about 1,000 customers ([research](../research.md)). The rule lives in every query and in no one place, so no tool can say that it holds.

Skelpy already draws boundaries that the compiler checks: an effect touches one row, a window sees only what a view lists, a person's value reaches only that person. An organisation is one more boundary, drawn the same way: once, in the program, and kept by the compiler and the server everywhere after.

## The design

```sky fragment
record Company {
  id: Id
  name: Text
}

shared companies: List[Company] = []

tenant Company members Member

record Member {
  id: Id
  person: Id
  role: Text
}

record Project {
  id: Id
  title: Text
}

shared members: List[Member] = []
shared projects: List[Project] = []
```

**`tenant Company members Member` declares the boundary.** `Company` is a record kept in one collection, whose rows are the organisations. `Member` is the record whose rows say who belongs to one: a person is a member of an organisation when a row of `Member` in it has `person == caller`. A program has at most one tenant.

**Every other row belongs to one organisation.** Each record kept in a collection, other than the tenant's own, has a field the compiler adds, named after the tenant, `company: Id`, which the program does not write. A write fills it with the organisation the effect runs in, and a row is never moved to another. The field is in the log and in every copy of a row, as any field is, so what a row belongs to can be read back; the program reads it as `project.company`, and does not set it.

**A window works inside one organisation.** Its address says which, `/acme-id/Projects`, and the server checks, on every call and every screen it opens, that the caller is a member there; a window of someone who is not is refused as a window without the screen's `allow`. A person of many organisations has a window in each, and moves between them by an address, `go` to a screen of another organisation being refused unless it is one they belong to. A screen that is not inside one, the page that lists a person's organisations or makes a new one, says so: `screen Start outside tenant`. `tenant`, like `caller`, is a name an effect, a view, and a screen read: the organisation they run in.

**An effect runs inside the organisation of whoever called it,** the window's, a message's sender's, or a gate's, and sees only its rows: `projects[id]` is `none` for a row of another, a `for`, a `count`, or a `sum` over a collection walks only its rows, a flow shows only its rows, and a write cannot reach another's. This is not a filter the program remembers: it is how a collection is read in a program with a tenant, so a read across two does not compile, since nothing in the language can name one. An effect that makes an organisation, `companies[id] <- Company { ... }` with a new `Id`, runs inside the one it makes, and writes its first member there.

**An effect crosses organisations only when it says so.** `effect bill_all() across tenants` reads and writes the rows of every organisation, each row still in its own. Only the operator and the clock may call one (`allow caller == operator` or `== clock`), and `skelpy map` lists each, with what it reads and writes, as a review reads it. A message sent from inside an organisation runs in the same one.

**What stays as it is.** A personal value belongs to a person, and `forget` clears it in every organisation, as before. A database a program connects to is the program's to keep apart: a query names `tenant` as any value. The one-row transaction is unchanged: a row is in one organisation, so a transaction is too.

## What was weighed

- *A person in one organisation only.* Simpler, and wrong for a consultant, an accountant, or anyone who works for more than one client; and it would put the organisation in the person, where a second device and `forget` would have to carry it.
- *A field the program writes, `company: Id`.* Visible in the code, and one more thing to remember on every record and every write, which is the mistake this step is there to remove. The field the compiler adds is visible where it matters: in the map, in the log, in a row read back.
- *No one but a member inside an organisation.* A project shared with someone of another company needs a guest; a relation that says `across tenants` is one, and lets a guest into only what its `allow` reads it in ([relations](relations.md)).
- *No effect across organisations.* An invoice run, a migration of everyone's rows, or a report for the operator needs one; one that says so, which only the operator or the clock calls, and which the map lists, is where a review looks.
- *A tenant as a database of its own.* That is where a large organisation goes when it moves to a machine of its own, the domains of 5.3; inside one log, the boundary is the compiler's.

## Steps

1. The compiler: `tenant ... members ...`, the field it adds, `tenant` as a name, `outside tenant`, `across tenants`, and the refusals: a record written with the field, an effect across organisations not called by the operator or the clock.
2. The runtime: each collection read and written inside the organisation of the call, the field filled, the address of a window and the check of membership on every call and screen, messages that keep their organisation.
3. The tools: `skelpy map` with the boundary and the effects that cross it, `skelpy surface` with the organisation a screen runs in, and a project written as a user would, with two companies and a person in both, checked in a real browser.

All three are built: `crates/skelpy-core/src/check/tenant.rs`, `crates/skelpy-runtime/src/world/tenant.rs`, the tools of `crates/skelpy/`, and [`projects/teams`](../../projects/teams).

## What building it changed

- **The first member is made with the organisation.** An effect says `outside tenant`, reads no organisation's rows, and makes an organisation with its first rows, each new and saying `company: id` of the organisation it made: they are all that one organisation's, which nothing else reaches before the call commits, so they are one transaction, which rule 1 of the [design limits](../design-limits.md) now says. It was first built as a message to the organisation made, and the window could not go into it until the message was taken; now `tell go Projects() in id` moves the window in as the call commits. The messages it sends run inside the organisation it made.
- **A gate may cross organisations,** as the operator and the clock may: a gate is a system the operator connected, and what it sends is checked by the effect it calls. `every` and a gate run effects outside any organisation or across them, since no one call of theirs is in one.
- **A message keeps its organisation,** through a restart: a message and a job of `after` carry the organisation of the call that sent it, in the log and in a checkpoint, and run in it. An effect across organisations names the one its message runs in, `after 0.ms remind() in o.id`, as for each organisation in a bounded `for`; an effect inside one, or outside any, names none, since its messages run in its own, or in the one it made, and a person who calls it does not choose another.
- **A copy of the organisations is kept as they are.** A replica of the companies is read inside a company as that company only, so the page of a person's companies shows each one's name from a copy without showing the others'.
- **A screen outside any organisation** says so in its setup, `outside tenant`, and the home screen is one, since a window opens at `/` in none. There a flow of the members reads the rows that name the caller, and of every other organisation's collection none; a `go` into an organisation names it, `go Projects() in m.company`, and the server checks the person is a member. A window goes from a screen of an organisation to another of the same one by `go`, and an effect tells a window to go to a screen of an organisation only from inside it.
- **A test and the operator name the organisation:** `add_project("x") as anna in acme` in a test, and `skelpy call app.sky add_project x --in <company>` for the operator, which a stamp of `--remote` signs with the call. A call in an organisation that is not there is refused.
- **What it costs.** A call reads the rows of its organisation through an index the server carries from one write to the next, and puts back each row it wrote in the place that row has in the whole collection, so it costs what it wrote, however many rows its organisation has. The part a call reads after it wrote holds what it wrote, in the order it left: a row written again keeps its place, a new one goes last, and a list written in another order keeps that order, among the rows of its organisation alone. A commit inside another organisation asks nothing of a window, and one inside its own works it out again only when it touched the rows the window reads, which serves a window of one person's rows too. The first build's `bench/tenant.ts` measured, and `tenant` of the bench of the world measures on the Rust build, a call among 20,000 rows of 100 organisations, each with a window, against the same program without a tenant.
- **An organisation taken away takes its rows.** Dropping an organisation's row, from inside it or across them, leaves its rows to the clock, which clears them in events `close` of at most 500 rows each, so no commit outgrows its bound (rule 18) however many rows it had, and a restart finds what is left. A window in it goes to the first screen. A person leaves an organisation when an effect of it drops their member row.
- **A migration keeps each row's organisation.** A `migrate` of a record of an organisation's rows says nothing of the organisation: the field goes from the row before to the row after. A step may say it, `company: ...`, which is the one place a program writes it, for rows written before the program had a tenant.
